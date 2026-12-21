//! Joining what reaches a read: the path that skipped a write, the union of the rest, and the
//! folds that keep a union from repeating itself.

use super::*;

impl IndexView<'_> {
    pub(super) fn otherwise(
        &self,
        offset: TextSize,
        hir: &FileHir,
        held: Held,
        otherwise: &phrost_body::Otherwise,
        budget: u8,
    ) -> Option<Held> {
        match otherwise {
            phrost_body::Otherwise::Unproved => Some(held),
            // The caller does not ask about a path that does not exist, and answering anything here
            // would put the value from before the construct back among the operands.
            phrost_body::Otherwise::Impossible => None,
            // A `foreach` whose every pass wrote: the path round it is the empty subject's, and a
            // subject that is never empty leaves none.
            phrost_body::Otherwise::UnlessEmpty { iterated, at } => {
                match self.never_empty(*at, hir, iterated, budget) {
                    true => None,
                    false => Some(held),
                }
            }
            // The same rule on the skipped path, through the same call `PathRoot::NotNull` makes for
            // the same reason: `array|false` from the standard library with an `if (!$row) { $row =
            // []; }` above it is an `array` after it.
            phrost_body::Otherwise::NotNull { refused } => {
                self.without_sentinels(offset, hir, held, *refused)
            }
            phrost_body::Otherwise::NotEmptyString => {
                Some(self.with_strings_holding(offset, hir, held, BuiltinTy::NonEmptyString))
            }
            phrost_body::Otherwise::NoneOfKinds { refused, kinds } => {
                let held = self.without_sentinels(offset, hir, held, *refused)?;
                Some(self.none_of_kinds(offset, hir, held, kinds))
            }
            // The guard let control into the write because the value was of this kind, so on the
            // path that skipped it the value is everything else the declaration listed.
            phrost_body::Otherwise::NotOfKind(kind) => {
                Some(self.of_kind(offset, hir, held, *kind, false, true))
            }
            // The path around a write guarded by `$x !== null` is where the value was null -- and
            // where it could not have been, there is no such path. Asked before the general kind,
            // which answers a contradiction with the kind: right for a guard read where the value is
            // used, and wrong here, where it would join a null to a `string` the signature already
            // promised. `if ($s !== null) { $s = trim($s); }` on a `string $s` is defensive code,
            // not a path.
            phrost_body::Otherwise::OfKind {
                kind: BuiltinTy::Null,
                ..
            } => match self.null_reach_of(hir, &held) {
                SentinelReach::Impossible => None,
                SentinelReach::Possible | SentinelReach::Certain => {
                    Some(Held::Builtin(BuiltinTy::Null))
                }
            },
            // And the mirror: the branch ran where the value was *not* of this kind, so around it
            // the value is of it. Sound because a type predicate has no third answer.
            phrost_body::Otherwise::OfKind { kind, settled } => {
                Some(self.of_kind(offset, hir, held, *kind, true, *settled))
            }
            phrost_body::Otherwise::NotOfClass(class) => {
                Some(match self.class_of_target(offset, hir, *class) {
                    Some(named) => self.not_of_class(offset, hir, held, named.as_str()),
                    // The class the guard named does not resolve, so what it ruled out is unknown.
                    None => held,
                })
            }
            phrost_body::Otherwise::OfClass(class) => {
                Some(match self.class_of_target(offset, hir, *class) {
                    Some(named) => self.also_of_class(offset, hir, held, &named),
                    // The class the guard named does not resolve, so what it proved is unknown and
                    // the value is whatever it already was.
                    None => held,
                })
            }
            // A claim written on the callee's docblock rather than in this vocabulary, so it
            // arrives as the path a reader standing in the branch that was not taken would have
            // resolved. What it points at is the same value `held` was read from, with the tag on
            // top -- so it replaces rather than narrows, and falls back to `held` where the callee
            // carries no tag after all.
            phrost_body::Otherwise::Reread(path) => Some(match budget.checked_sub(1) {
                Some(budget) => self.resolve_path(offset, hir, path, budget).unwrap_or(held),
                None => held,
            }),
        }
    }

    /// A value with the empty array taken out of it, or `None` when that is all it was.
    pub(super) fn without_empty_array(held: Held) -> Option<Held> {
        let empty = |held: &Held| matches!(held, Held::Record(fields) if fields.is_empty());
        match held {
            held if empty(&held) => None,
            Held::OneOf(operands) => {
                let kept = operands
                    .into_vec()
                    .into_iter()
                    .filter(|held| !empty(held))
                    .collect::<Vec<_>>();
                (!kept.is_empty()).then(|| Self::one_of(kept))
            }
            held => Some(held),
        }
    }

    /// One value out of several, reduced to what can honestly be reached through it.
    ///
    /// A union, so only what every operand agrees on is there. Shared by the two roots that produce
    /// one -- an operator that chose between values written side by side, and a name several
    /// branches may have written -- because the reductions are about the *types*, not about which
    /// shape wrote them: a `mixed` swallows the rest either way, and two operands naming one class
    /// are one class either way.
    ///
    /// `unless` says what ruled an operand out for the next one to have been chosen -- see
    /// [`phrost_body::Unless`], which is where the difference between `??` and `?:` lives.
    pub(crate) fn union_of(
        &self,
        offset: TextSize,
        hir: &FileHir,
        mut resolved: Vec<Held>,
        unless: phrost_body::Unless,
    ) -> Option<Held> {
        // `mixed` is already every type, null included, and PHP has no spelling for `?mixed`.
        // `$data[$key] ?? NULL` on an `array<string, mixed>` is written constantly, and a union
        // built out of it would make every argument the value is passed on to read as possibly
        // null.
        if let Some(index) = resolved
            .iter()
            .position(|held| self.kind_of_held(hir, held) == Some(BuiltinTy::Mixed))
        {
            return Some(resolved.swap_remove(index));
        }

        // What chose the next operand cannot have survived in the one it skipped -- so keeping it
        // there would make the one thing the operator was written to rule out read as still
        // possible. `match` rules out nothing, and an arm that resolves to null stays exactly
        // that: a `match` arm is not a fallback for the ones after it.
        let last = resolved.len().checked_sub(1)?;
        let mut narrowed = Vec::with_capacity(resolved.len());
        for (index, held) in resolved.into_iter().enumerate() {
            if unless == phrost_body::Unless::Nothing || index == last {
                narrowed.push(held);
                continue;
            }
            // Believed to be nothing but null, and not the operand that is always kept -- so it
            // drops out rather than joining the union as a type nobody could observe.
            let Some(held) = self.without_null(held) else {
                continue;
            };
            narrowed.push(match unless {
                // `?:` tested truthiness, so the `false` went with the null -- and it is the
                // half that matters in practice, because `false` is how the standard library
                // reports "nothing": `tempnam(...) ?: NULL` is a `?string`, never a
                // `string|false|null`. Through the same call `$x !== FALSE` narrows by. And an
                // empty array, which is never truthy either.
                phrost_body::Unless::Falsy => {
                    let Some(held) = Self::without_empty_array(self.of_kind(
                        offset,
                        hir,
                        held,
                        phrost_model::BuiltinTy::False,
                        false,
                        true,
                    )) else {
                        continue;
                    };
                    // And a string it hands on is one that was not falsy: `$name ?: 'Guest'`.
                    self.with_strings_holding(
                        offset,
                        hir,
                        held,
                        phrost_model::BuiltinTy::NonFalsyString,
                    )
                }
                phrost_body::Unless::Null | phrost_body::Unless::Nothing => held,
            });
        }
        // `$rows = $thing->rows() ?? [];` unions what the call declares with what the literal is,
        // and an empty literal resolves to a bare `array` -- so the element type was stated on one
        // side and absent on the other, and iterating the union yielded nothing at all. 65
        // occurrences of `) ?? []` in one real project, every `foreach` over the result untyped.
        //
        // The bare side is not an alternative here: an empty array holds nothing, so it contributes
        // no element and the other operand is the whole of what can come out. Only against an
        // operand that *states* its element -- a bare `array` beside a `string` is a real
        // alternative and stays.
        let states_an_element = |held: &Held| self.element_of_held(offset, hir, held).is_some();
        if narrowed.len() > 1 && narrowed.iter().any(states_an_element) {
            narrowed.retain(|held| {
                !matches!(self.kind_of_held(hir, held), Some(BuiltinTy::Array))
                    || states_an_element(held)
            });
        }

        Some(match narrowed.len() {
            1 => narrowed.remove(0),
            // Every operand naming the same one class is not a choice the code made:
            // `$row = load() ?? new Row()` holds a `Row`, and calling it `Row|Row` would render a
            // union nobody wrote.
            //
            // The operand kept is a *nullable* one where the operands disagree about the null,
            // because naming one class is a claim about the class and not about whether the value
            // is there. `$row = $this->find(); if ($c) { $row = new Row(); }` joins a `?Row` with a
            // `Row` and holds a `?Row` -- reducing to the write dropped the null on the path the
            // branch did not take, which is the whole of what the join was asked. `??` and `?:`
            // are unaffected: their left operand had its null taken off by `unless` above, so both
            // operands are already non-null by the time this runs.
            _ if self.every_operand_names_one_class(offset, hir, &narrowed) => {
                let keep = narrowed
                    .iter()
                    .position(|held| self.takes_a_null_off(held))
                    .unwrap_or(0);
                narrowed.remove(keep)
            }
            _ => {
                let flat = self.operands_of_unions(offset, hir, narrowed);
                self.without_repeated_scalars(hir, Self::one_of(flat))
            }
        })
    }

    /// Each operand that is a union written or interned, as its operands.
    ///
    /// [`Self::one_of`] flattens a built union and cannot see into the other two spellings, having
    /// no type table: `$f ? $payload['k'] : ''` on an `array<string, list<int>|string>` joined an
    /// interned `list<int>|string` with a literal, and rendered `array<int, int>|string|string` --
    /// the repeat [`Self::without_repeated_scalars`] exists to drop, hidden one level down where it
    /// could not compare it. The null an interned union keeps outside it comes back as an operand.
    pub(super) fn operands_of_unions(
        &self,
        offset: TextSize,
        hir: &FileHir,
        operands: Vec<Held>,
    ) -> Vec<Held> {
        let mut flat = Vec::with_capacity(operands.len());
        for held in operands {
            let nullable = match &held {
                Held::Nullable(_) => true,
                Held::Stored { ty, .. } => matches!(
                    self.skeleton.types().get(*ty),
                    phrost_ty::TypeRef::Nullable(_)
                ),
                _ => false,
            };
            let Some(parts) = (match &held {
                Held::Written(_) | Held::Stored { .. } | Held::Nullable(_) => {
                    self.union_operands(offset, hir, &held)
                }
                _ => None,
            }) else {
                flat.push(held);
                continue;
            };
            flat.extend(parts.into_iter().map(|part| part.held));
            if nullable {
                flat.push(Held::Builtin(BuiltinTy::Null));
            }
        }
        flat
    }

    /// Drops an operand that is a scalar another operand already named.
    ///
    /// The scalar half of the rule above it, and a join is where both are needed: reading each arm
    /// where it was written makes the arms *agree* far more often than they used to.
    /// `is_array($v) ? $v[1] : $v` on a `string|array<int, string>` leaves a `string` on either
    /// side, and `string|string` is a union nobody wrote -- it renders in a diagnostic as though
    /// the code offered a choice, and every reader that takes a union apart pays for an operand
    /// that adds nothing.
    ///
    /// After the join is built rather than over the arms, because an arm can be a union in its own
    /// right and its operands only become comparable once they are operands. `$alter` written in
    /// three `switch` arms -- two string literals and a `str_replace`, which declares
    /// `string|array` -- reads as `string|string|array` for exactly as long as the third arm is
    /// still one value.
    ///
    /// Scalars only, because they are the operands nothing distinguishes once the name matches.
    /// Two classes of one name can still differ in what they were applied to, and two containers
    /// of one kind differ in what they hold -- so those are left to the class rule, which asks the
    /// catalog rather than the spelling.
    pub(super) fn without_repeated_scalars(&self, hir: &FileHir, held: Held) -> Held {
        match held {
            // The null a join folded out sits outside the operands, so the union to look in is one
            // level down.
            Held::Nullable(inner) => Self::nullable(self.without_repeated_scalars(hir, *inner)),
            Held::OneOf(operands) => {
                let mut seen: Vec<BuiltinTy> = Vec::new();
                // An empty array beside another array is one of its values: `array{}|array` is the
                // `array` a falsy guard on one branch and nothing on the other leave.
                // The kinds are asked only of a union that holds an empty array at all, which is
                // nearly none of them: this runs for every union a join or an operator builds.
                //
                // Only beside an array that may itself be empty. A record with keys, or a
                // `non-empty-array`, is an array `[]` is not one of: `$d = ['a' => 1]; if ($reset)
                // { $d = []; }` joined to `array{a: int}` and read as surely holding `a`.
                let empty = |held: &Held| matches!(held, Held::Record(fields) if fields.is_empty());
                let empty_beside_an_array = operands.iter().any(empty)
                    && operands.iter().any(|held| {
                        !matches!(held, Held::Record(_))
                            && self.kind_of_held(hir, held) == Some(BuiltinTy::Array)
                            && !self.declared_non_empty(hir, held)
                    });
                // A declared value -- `'key'` of a `'key'|'password'` -- is a value, not a repeat
                // of the string it is of: two of them are two, and the same one twice is one.
                // Only beside a string or an int no value names does it fold into the kind, which
                // is the rule both union constructors have (`values_beside_their_kind`).
                let values: Vec<Option<phrost_model::LiteralTy>> = operands
                    .iter()
                    .map(|held| self.literal_of_held(hir, held))
                    .collect();
                let unstated = |wanted: fn(BuiltinTy) -> bool| {
                    operands.iter().zip(&values).any(|(held, value)| {
                        value.is_none() && self.scalar_named(hir, held).is_some_and(wanted)
                    })
                };
                let (unstated_string, unstated_int) = (
                    unstated(BuiltinTy::is_string),
                    unstated(|kind| kind == BuiltinTy::Int),
                );
                let mut seen_values: Vec<phrost_model::LiteralTy> = Vec::new();
                // Two strings are one, holding what both are known to: `''` written in one arm and
                // `'name'` in another join to a `string`, whichever spelling each arrived in. Where
                // the first of them stood, so a union still reads in the order it was written.
                let strings = operands
                    .iter()
                    .zip(&values)
                    .filter(|(_, value)| unstated_string || value.is_none())
                    .filter_map(|(held, _)| self.scalar_named(hir, held))
                    .filter(|scalar| scalar.is_string())
                    .collect::<Vec<_>>();
                let string = match strings.len() > 1 {
                    true => strings
                        .iter()
                        .copied()
                        .reduce(|seen, one| seen.string_join(one).unwrap_or(seen)),
                    false => None,
                };
                // A record is a fourth spelling of `array` to `scalar_named`, which is right for
                // what an operator produces and wrong here: two records are two different arrays,
                // and a record beside a bare `array` is one of its values rather than the operand
                // to keep. Read as a repeat, the bare one went -- `array $cmd` joined with the
                // `[$cmd]` a branch wrote read as only ever holding that one element, which is the
                // more specific claim of the two and the one the code does not make.
                let bare_array = operands.iter().any(|held| {
                    !matches!(held, Held::Record(_))
                        && self.scalar_named(hir, held) == Some(BuiltinTy::Array)
                });
                let mut kept = Vec::with_capacity(operands.len());
                for (held, value) in operands.into_vec().into_iter().zip(values) {
                    let is_value = value.is_some();
                    // A value stays itself, once -- unless a string or an int no value names sits
                    // beside it, where it is one of the kind's values and the kind's rules take it.
                    if let Some(value) = value {
                        let folds = match value.kind().is_string() {
                            true => unstated_string,
                            false => unstated_int,
                        };
                        if !folds {
                            if !seen_values.contains(&value) {
                                seen_values.push(value);
                                kept.push(held);
                            }
                            continue;
                        }
                    }
                    if empty_beside_an_array
                        && matches!(&held, Held::Record(fields) if fields.is_empty())
                    {
                        continue;
                    }
                    if bare_array && matches!(held, Held::Record(_)) {
                        continue;
                    }
                    if matches!(held, Held::Record(_)) {
                        kept.push(held);
                        continue;
                    }
                    match (self.scalar_named(hir, &held), string) {
                        (Some(scalar), Some(joined)) if scalar.is_string() => {
                            if !seen.contains(&joined) {
                                seen.push(joined);
                                // A value standing first for its kind is written as the kind:
                                // `''` beside a `string` is the `string`.
                                kept.push(match scalar == joined && !is_value {
                                    true => held,
                                    false => Held::Builtin(joined),
                                });
                            }
                        }
                        (Some(scalar), _) if seen.contains(&scalar) => {}
                        (Some(scalar), _) => {
                            seen.push(scalar);
                            kept.push(match is_value {
                                true => Held::Builtin(scalar),
                                false => held,
                            });
                        }
                        (None, _) => kept.push(held),
                    }
                }
                Self::one_of(kept)
            }
            held => held,
        }
    }

    /// The builtin a held type is *exactly*, and `None` for anything with more to it.
    ///
    /// Not [`kind_of_held`](IndexView::kind_of_held), which answers what a type predicate would
    /// see: there a class is an `object` and a `list<Foo>` is an `array`, which is right for
    /// `is_object` and wrong here -- a `list<Foo>` and a `list<Bar>` would fold into one. Only the
    /// three spellings of a bare builtin answer, because they are the same type written three
    /// ways: a cast states one outright, a declaration in this file writes one into its arena, and
    /// the index interns one.
    pub(crate) fn scalar_named(&self, hir: &FileHir, held: &Held) -> Option<BuiltinTy> {
        match held {
            Held::Builtin(builtin) => Some(*builtin),
            Held::Written(id) => match hir.type_ref(*id) {
                phrost_hir::TypeRefData::Builtin(builtin) => Some(*builtin),
                _ => None,
            },
            Held::Stored { ty, .. } => match self.skeleton.types().get(*ty) {
                phrost_ty::TypeRef::Builtin(builtin) => Some(*builtin),
                _ => None,
            },
            // A fourth spelling of `array`, and the note above about three was written before it
            // existed. `['a' => 1] + ['b' => 2]` is two records and an array, and without this arm
            // the operator answered nothing where it used to answer `array` -- which is the whole
            // hazard of adding a spelling: the helper that knows them all has to learn it too.
            Held::Record(_) => Some(BuiltinTy::Array),
            _ => None,
        }
    }

    /// Whether every one of several held types names the same single class.
    ///
    /// The N-ary form of [`name_one_class`](Self::name_one_class), asked where a whole union's
    /// operands have to be told apart from a single choice the code made: two arms of a `match`
    /// naming one class are not a choice between two things, and three arms doing the same are
    /// not a choice between three.
    pub(super) fn every_operand_names_one_class(
        &self,
        offset: TextSize,
        hir: &FileHir,
        held: &[Held],
    ) -> bool {
        let Some((first, rest)) = held.split_first() else {
            return false;
        };
        rest.iter()
            .all(|other| self.name_one_class(offset, hir, first, other))
    }
}

impl IndexView<'_> {
    /// Whether what a path holds can never be the empty array: a literal written with something in
    /// it and untouched since, a declared `non-empty-*` or a shape with a key it does not mark
    /// optional, a record with such a key, or an enum's `cases()` when the enum has one.
    ///
    /// `cases()` is declared `array` on `UnitEnum` and typed as a list of the enum, and a list may
    /// be empty -- which only an enum without a case is. PHPStan reads it as the shape of the cases
    /// themselves; the half of that this needs is only that there is at least one.
    pub(crate) fn never_empty(
        &self,
        at: TextSize,
        hir: &FileHir,
        path: &phrost_body::ValuePath,
        budget: u8,
    ) -> bool {
        if let Some((phrost_body::PathStep::MethodReturn { name, .. }, receiver)) =
            path.steps.split_last()
            && name.as_str().eq_ignore_ascii_case("cases")
            && let phrost_body::PathRoot::Class(target) = path.root
            && receiver.is_empty()
            && let Some(class) = self.class_of_scope(at, hir, target)
        {
            return self.class_header(class.as_str()).is_some_and(|header| {
                header.kind == phrost_sema::ClassKind::Enum
                    && self
                        .members(class.as_str())
                        .members()
                        .iter()
                        .any(|member| member.row.kind == phrost_sema::MemberKind::EnumCase)
            });
        }
        // A local the cases were put in: `$stages = Stage::cases(); foreach ($stages as ...)`.
        if let phrost_body::PathRoot::Local(name) = &path.root
            && path.steps.is_empty()
            && let Some(bound) = phrost_body::local_binding(
                hir,
                at,
                name.as_str(),
                &|hir, expr| self.call_never_returns(at, hir, expr),
                &self.asserting(),
            )
            && matches!(bound.value.root, phrost_body::PathRoot::Class(_))
            && let Some(budget) = budget.checked_sub(1)
            && self.never_empty(bound.written_at.unwrap_or(at), hir, &bound.value, budget)
        {
            return true;
        }
        let Some(held) = self.resolve_path(at, hir, path, budget) else {
            return false;
        };
        // Truthy is non-empty only for an array: a `Traversable` that passed `if (!$rows)` is an
        // object, and an object is truthy however many elements it yields. A record built from a
        // literal is not read off its type either -- whether it still holds something is what
        // `proven_truthy` asks of the binding, see `declared_non_empty`.
        (self.kind_of_held(hir, &held) == Some(phrost_model::BuiltinTy::Array)
            && self.proven_truthy(at, hir, path))
            || self.declared_non_empty(hir, &held)
    }
}
