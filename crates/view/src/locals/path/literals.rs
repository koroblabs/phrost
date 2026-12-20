//! A literal's value: where it is evaluated, the fields a keyed literal records, the slots that
//! agree, and a list literal's element.

use super::*;

impl IndexView<'_> {
    /// What a name held on the path that skipped every branch that wrote it.
    ///
    /// The guard that let control into those branches said what the value was *not*, so the path
    /// that skipped them is the path where it was: `if (!$x instanceof T) { $x = makeT(); }` leaves
    /// a `T` behind it whatever the declaration said, and `if (!$x) { $x = default(); }` leaves
    /// something that is not null. `None` where the claim and the value contradict each other --
    /// nothing but null, past a guard that ruled null out -- which is the whole answer for
    /// `$x = NULL; if (!$x) { $x = new Foo(); }`: the write is the only operand left.
    /// What a record literal names, when every one of its entries names a slot.
    ///
    /// `['id' => 1, 'when' => new DateTimeImmutable()]` is an `array{id: int, when: DateTimeImmutable}`
    /// and was a bare `array` until this existed -- which is the reason a value read back out of one
    /// had no type, and through that the reason a call on such a value was invisible to every check
    /// that asks what a receiver is.
    ///
    /// All or nothing on the *keys* and never on the values, which is the opposite of
    /// [`Self::list_literal_element`] and follows from what each claims. A list's element type is a
    /// union, so one silent entry makes it narrower than the truth; a record's field is a slot, so a
    /// silent entry is a key that is certainly there holding something unstated. `mixed` says exactly
    /// that, and it is the word `returned_shape` already writes into a docblock for the same entry.
    ///
    /// One element that is not a literal key ends it: a bare entry means the array is a list, a
    /// computed key names a slot this layer cannot identify, and a spread brings keys from somewhere
    /// else. Each is a reason the literal says less than a record would claim.
    /// Where the entries of a literal are read: at its closing bracket, which is where PHP has
    /// evaluated every one of them and not yet done anything with the array.
    ///
    /// Not at the position the literal was asked about from. That is usually the start of the
    /// assignment holding it, where an assignment written *inside* the literal has not happened:
    /// Symfony builds a list of candidate class names as `[$name = str_replace(...), $prefix .
    /// $name, str_replace('\\', '_', $name)]`, and read from before the literal the later entries
    /// saw `$name` unbound, the `$subject is string` test on `str_replace` unsettled, and the entry
    /// as `string|string[]`. Only a bare entry has no range of its own, so the literal's end
    /// stands in for each -- which misreads `[$x, $x = 5]`, a spelling nobody writes.
    ///
    /// Never later than that, either: a literal read from a use further down would see writes made
    /// after it was built. And at its closing bracket rather than past it, because past it is
    /// where `$this->settings = [$this->settings]` *ends*, and a write ending at a position has
    /// happened there -- so the guard `is_string($this->settings)` around it read as stale and the
    /// entry as the declared `string[]`, inside the very write that was replacing it.
    pub(super) fn where_a_literal_is_evaluated(literal: phrost_model::TextRange) -> TextSize {
        literal.end() - TextSize::from(1)
    }

    pub(super) fn record_literal_fields(
        &self,
        hir: &FileHir,
        expr: phrost_hir::ExprId,
        budget: u8,
    ) -> Option<Box<[(phrost_model::Name, Held)]>> {
        let phrost_hir::body::ExprData::ArrayLiteral {
            elements, range, ..
        } = hir.expr(expr)
        else {
            return None;
        };
        let offset = Self::where_a_literal_is_evaluated(*range);
        let items = hir.expr_list(*elements);
        if items.is_empty() || items.len() > LITERAL_ENTRIES {
            return None;
        }

        let mut fields: Vec<(phrost_model::Name, Held)> = Vec::with_capacity(items.len());
        // PHP's own counter. A bare entry takes the next index, and an integer key written out
        // moves the counter past it -- which is the whole of how `[1, 5 => 2, 3]` is keyed.
        let mut next = 0_usize;
        for &item in items {
            let (name, value) = match hir.expr(item) {
                phrost_hir::body::ExprData::ArrayElement {
                    kind: phrost_hir::body::ArrayElementKind::LiteralKey { name, .. },
                    value,
                    ..
                } => {
                    if let Ok(written) = name.as_str().parse::<usize>() {
                        next = written.saturating_add(1);
                    }
                    (name.clone(), *value)
                }
                // A spread contributes another array's entries in place. When what it spreads is
                // itself a record its arity is known, so the slots can be spliced in -- PHP
                // renumbers the integer keys from where the counter stands and keeps the string
                // ones, which is exactly what this does. `[$flag, ...$pair]` is how a caller adds
                // one field to a tuple a callee built, and reading it as a bare element type put
                // the `bool` among the operands of every slot.
                phrost_hir::body::ExprData::ArrayElement {
                    kind: phrost_hir::body::ArrayElementKind::Spread,
                    value,
                    ..
                } => {
                    let path = phrost_body::value_path_of(hir, *value)?;
                    let spread = self.resolve_path(offset, hir, &path, budget.checked_sub(1)?)?;
                    let Held::Record(inner) = spread else {
                        return None;
                    };
                    for (key, held) in inner {
                        let key = match key.as_str().parse::<usize>() {
                            Ok(_) => {
                                let renumbered = phrost_model::slot_name(next)?;
                                next += 1;
                                renumbered
                            }
                            Err(_) => key,
                        };
                        Self::put_in_slot(&mut fields, key, held);
                        if fields.len() > LITERAL_ENTRIES {
                            return None;
                        }
                    }
                    continue;
                }
                // A computed key names a slot this layer cannot identify, which makes every index
                // after it unknown -- so the literal keeps the bare element type it had.
                phrost_hir::body::ExprData::ArrayElement { .. } => return None,
                // A bare entry, which is what a list literal is made of. It is not wrapped at all --
                // see `ArrayElementKind`, which exists so that it is not -- so its slot is the
                // position, and the element *is* its own expression.
                _ => {
                    let name = phrost_model::slot_name(next)?;
                    next += 1;
                    (name, item)
                }
            };
            let held = phrost_body::value_path_of(hir, value)
                .and_then(|path| self.resolve_path(offset, hir, &path, budget.checked_sub(1)?))
                .unwrap_or(Held::Builtin(BuiltinTy::Mixed));
            Self::put_in_slot(&mut fields, name, held);
        }
        Some(fields.into_boxed_slice())
    }

    /// What every slot of a record holds, when they all hold the same thing.
    ///
    /// `None` for anything else, including a record whose slots disagree: flattening those into a
    /// union is the approximation [`Self::list_literal_element`] refuses for its own entries, and a
    /// spread is where it would otherwise come back.
    pub(super) fn slots_that_agree(
        &self,
        offset: TextSize,
        hir: &FileHir,
        held: &Held,
    ) -> Option<Held> {
        let Held::Record(fields) = held else {
            return None;
        };
        let (_, first) = fields.first()?;
        fields
            .iter()
            .all(|(_, value)| value == first)
            .then(|| self.shape_values(offset, hir, held))
            .flatten()
    }

    /// Puts a value in a slot, replacing whatever was there.
    ///
    /// PHP keeps the last of a repeated key and so does this. A record holding one name twice would
    /// answer whichever the lookup reached first, which is not what runs.
    pub(super) fn put_in_slot(
        fields: &mut Vec<(phrost_model::Name, Held)>,
        name: phrost_model::Name,
        held: Held,
    ) {
        match fields.iter_mut().find(|(named, _)| *named == name) {
            Some(slot) => slot.1 = held,
            None => fields.push((name, held)),
        }
    }

    /// What every entry of a list literal holds, when every one of them says.
    ///
    /// `[new Row(), new Row()]` is a `Row[]`, and `[1, 'x']` is an `int|string`. Bounded at
    /// [`LITERAL_ENTRIES`], because a framework's render array is a literal with hundreds of entries
    /// and this runs on the path a keystroke takes -- past the bound the answer is the bare `array`
    /// it always was.
    ///
    /// `None` the moment an entry answers nothing, for the reason the caller states: a union of the
    /// entries that did answer is narrower than the truth, and a type narrower than the truth reports
    /// correct code.
    pub(super) fn list_literal_element(
        &self,
        hir: &FileHir,
        expr: phrost_hir::ExprId,
        budget: u8,
    ) -> Option<Held> {
        let phrost_hir::body::ExprData::ArrayLiteral {
            elements, range, ..
        } = hir.expr(expr)
        else {
            return None;
        };
        let offset = Self::where_a_literal_is_evaluated(*range);
        let items = hir.expr_list(*elements);
        if items.is_empty() || items.len() > LITERAL_ENTRIES {
            return None;
        }

        let mut held = Vec::with_capacity(items.len());
        for &item in items {
            // A `...$rest` contributes the *elements* of what it spreads rather than itself, so
            // `[...$rows]` on a `Row[]` is a `Row[]` and not an array of arrays. The one entry shape
            // that is not simply a value.
            let spread = match hir.expr(item) {
                phrost_hir::body::ExprData::ArrayElement {
                    kind: phrost_hir::body::ArrayElementKind::Spread,
                    value,
                    ..
                } => Some(*value),
                _ => None,
            };
            let path = phrost_body::value_path_of(hir, spread.unwrap_or(item))?;
            let resolved = self.resolve_path(offset, hir, &path, budget.checked_sub(1)?)?;
            let entry = match spread {
                // A record has no uniform element on purpose -- a keyed read that misses one slot
                // must stay a miss -- so what a spread of one contributes is asked the other way,
                // as every slot at once.
                //
                // Only where the slots **agree**, which is this rule's own refusal arriving one
                // level in. `[...$pair]` on an `array{0: Row, 1: Row}` is a `Row[]` and loses
                // nothing; on an `array{0: string, 1: array}` the union is what every entry of the
                // outer literal would have to be, and the positions that said otherwise are gone.
                // Laravel spreads exactly such a pair and destructures the result, and reading the
                // union put a `bool` among the operands of a slot holding an event name.
                Some(_) => match self.slots_that_agree(offset, hir, &resolved) {
                    Some(values) => values,
                    None => self.element_of_held(offset, hir, &resolved)?,
                },
                None => resolved,
            };
            // A `mixed` entry is the shape of not answering, so the literal says nothing about what
            // it holds -- `[1, $unknown]` reading as `mixed[]` costs a reader the doubt and says
            // nothing the bare `array` did not.
            //
            // Through `kind_of_held` and not by matching the arm, because a builtin arrives in three
            // spellings: a `mixed` parameter's type is a written reference into this file's arena or
            // an interned id, and only a cast produces the arm.
            if self.kind_of_held(hir, &entry) == Some(BuiltinTy::Mixed) {
                return None;
            }
            held.push(entry);
        }
        // The same reduction a join makes, and for the same reason: `[...$rows, new Row()]` reaches
        // here as an interned `Row` beside a built one, which would render `Row|Row`. Two helpers
        // already know how to fold an operand spelled twice -- and reaching for them rather than
        // comparing the arms is the difference between one rule and two that drift.
        Some(match held.len() {
            0 => return None,
            1 => held.remove(0),
            _ if self.every_operand_names_one_class(offset, hir, &held) => held.remove(0),
            _ => self.without_repeated_scalars(hir, Self::one_of(held)),
        })
    }
}
