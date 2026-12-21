//! The assignment that last wrote a name before a position, and what can stand between it and the
//! read: a write-back through a reference, a container filled since, a loop the value depends on.

use super::*;

impl Scope {
    /// Whether `offset` is inside the value of an assignment to `name` that starts after `after`.
    pub(super) fn inside_an_assignment_to(
        hir: &FileHir,
        offset: TextSize,
        name: &str,
        after: TextSize,
    ) -> bool {
        // Only the statement the offset is in, per scope around it. An assignment whose value holds
        // the offset is an expression of the innermost statement holding the offset -- nested
        // statements are disjoint from their parent's own expressions -- so that statement is the
        // only one worth reading. Walking every expression in the file instead ran once per read of
        // an annotated local, and a long procedural file has thousands of them.
        let mut inside = false;
        for scope in crate::scope::Scope::chain_at(hir, offset) {
            let Some(statement) = BodyFacts::of(hir).innermost_statement(hir, scope.body(), offset)
            else {
                continue;
            };
            crate::walk::visit_one_statement(hir, statement, &mut |hir, expr| {
                if inside {
                    return;
                }
                let ExprData::Assign { target, value, .. } = hir.expr(expr) else {
                    return;
                };
                if hir.expr(expr).range().start() < after {
                    return;
                }
                if matches!(hir.expr(*target), ExprData::Variable { name: written, .. } if written.as_str() == name)
                    && hir.expr(*value).range().contains_inclusive(offset)
                {
                    inside = true;
                }
            });
            if inside {
                break;
            }
        }
        inside
    }

    /// The newest call before `offset` that surely ran and filled `name` by reference, where
    /// lowering knows the call does -- see [`BodyFacts::written_back`].
    ///
    /// Once the call has run, and also *at* its start: a guard written around the call -- `if
    /// (preg_match($p, $s, $m))` -- resolves what it narrows at its condition's start, and is about
    /// what the call left there. Never inside its arguments, which are read before it writes:
    /// `preg_match('/^./u', $pattern, $pattern)` matches against the string the name held.
    ///
    /// Only a call control certainly came through: one in a branch the position is not on, or on
    /// the right of an `&&`, left the name as it was on some path, and the by-reference root the
    /// name falls back to already reads it that way.
    pub(super) fn written_back_before(
        &self,
        hir: &FileHir,
        offset: TextSize,
        name: &str,
        never: crate::walk::NeverReturns<'_>,
    ) -> Option<(TextSize, ValuePath)> {
        let facts = BodyFacts::of(hir);
        let mut found: Option<(TextSize, ExprId)> = None;
        for site in facts.written_back(self.body()) {
            if !site.root.as_ref().is_some_and(|root| root.as_str() == name)
                || !(site.range.start() == offset || site.range.end() <= offset)
                || found.is_some_and(|(seen, _)| seen > site.range.start())
                || facts.reach_of(hir, site, offset, never) != Some(Reach::Certain)
            {
                continue;
            }
            found = Some((site.range.start(), site.expr));
        }
        let (at, argument) = found?;
        let subject = crate::path::path_of(hir, argument)?;
        Some((
            at,
            ValuePath::of(PathRoot::ByReference {
                subject: Box::new(subject),
                at,
            }),
        ))
    }

    /// Whether a binding is the empty array written out: `$found = [];`.
    pub(super) fn empty_literal(hir: &FileHir, value: &ValuePath) -> bool {
        match value.root {
            PathRoot::ArrayLiteral(literal) if value.steps.is_empty() => matches!(
                hir.expr(literal),
                ExprData::ArrayLiteral { elements, .. } if elements.is_empty()
            ),
            _ => false,
        }
    }

    /// The empty array a name was bound to at `at`, beside what calls that may have run since
    /// left in it: `$query = []; if ($string) { parse_str($string, $query); }`.
    ///
    /// `[]` is how PHP declares the variable a call fills by reference, and it is `array{}` -- so
    /// read alone past such a call it says the call put nothing there, and every read of a key is
    /// then impossible. A call the position certainly came through is the narrow walk's, which
    /// replaces the literal outright (`contract_narrowed`); this is for the calls in a branch or a
    /// loop the position is not in, which may not have run and so join rather than replace.
    ///
    /// Each operand is the name read where its branch ends, which is past the call's statement
    /// and so where that walk reads the call -- or reads nothing, for a call that takes the name by
    /// value, and the operand is then the literal again. Only the latest construct's calls, for
    /// the reason `maybe_written` gives: the value before it is read where it begins, and holds
    /// any earlier ones. Only for the empty literal, where a call is the one thing that gives the
    /// name a value: any other binding is already a claim, and a by-reference parameter leaves a
    /// claim standing unless it contradicts it.
    pub(super) fn maybe_filled_since(
        &self,
        hir: &FileHir,
        at: TextSize,
        offset: TextSize,
        name: &str,
        never: crate::walk::NeverReturns<'_>,
    ) -> Option<ValuePath> {
        let facts = BodyFacts::of(hir);
        let mut since: Option<TextSize> = None;
        let mut ends: Vec<TextSize> = Vec::new();
        let mut named = None;
        for site in facts.handed_over(self.body()) {
            if !site.root.as_ref().is_some_and(|root| root.as_str() == name)
                || site.range.start() <= at
                || site.range.end() > offset
            {
                continue;
            }
            let Some(Reach::Possible(before)) = facts.reach_of(hir, site, offset, never) else {
                continue;
            };
            let Some(end) = facts.branch_end(site, offset) else {
                continue;
            };
            match since {
                Some(seen) if seen > before => continue,
                Some(seen) if seen < before => ends.clear(),
                _ => {}
            }
            since = Some(before);
            named = site.root.clone();
            if !ends.contains(&end) {
                ends.push(end);
            }
        }
        let before = since?;
        let named = named?;
        let local = || ValuePath::of(PathRoot::Local(named.clone()));
        Some(ValuePath::of(PathRoot::MaybeWritten {
            writes: ends
                .into_iter()
                .map(|end| crate::path::WriteSite {
                    value: local(),
                    at: end,
                })
                .collect(),
            read: Box::new(local()),
            before,
            otherwise: crate::path::Otherwise::Unproved,
        }))
    }

    pub(super) fn assignment_before(
        &self,
        hir: &FileHir,
        offset: TextSize,
        name: &str,
        never: crate::walk::NeverReturns<'_>,
        asserts: crate::walk::AssertsArguments<'_>,
    ) -> Option<(TextSize, ValuePath)> {
        let mut fixed = FixedPoint::default();
        let noted = self.assignment_before_noting(hir, offset, name, never, asserts, &mut fixed);
        let FixedPoint {
            reached: fixed_point,
            passes: from_itself,
        } = fixed;
        // A parameter nothing assigns before the loop is the value the loop begins with, so the
        // unrolled pass below joins it -- read where the loop is arrived at, which is also where the
        // join ranks: a guard inside the loop, above the read, is later and still says more.
        let Some((at, value)) = noted else {
            let first = from_itself.iter().min_by_key(|pass| pass.arrives)?;
            self.parameter(hir, name)?;
            let arrives = first.arrives;
            let before = ValuePath::of(PathRoot::Local(first.name.clone()));
            return Some((
                arrives,
                ValuePath::of(PathRoot::Generalized(Box::new(Self::carried_from_itself(
                    before,
                    arrives,
                    from_itself,
                )))),
            ));
        };
        // A write the loop makes from the name's own value was left out below, so what the name
        // held before it stands for every pass -- as its kind, which is the claim that stays true.
        // Not over an array literal, whose emptiness the readers of a binding ask about directly
        // and whose slots the record layer fills in.
        //
        // Beside it, what such a write makes of that value, when it reads the name directly:
        // `$text = preg_replace($rule, '', $text)` at the end of a pass hands the next one a
        // `?string`, and without it every read above the write was the `string` the loop began
        // with -- so `preg_match_all($rule, $text)` passed a null nobody saw. One pass unrolled,
        // read where the write stands, where the name is still what came before the loop (a read
        // inside the write never joins the write), and as its kind, so a literal that grows each
        // pass is not a literal. Only a direct read: through a second variable the join walks the
        // loop again one write at a time, which is what made every such name the union of
        // everything it ever held.
        if fixed_point && !matches!(value.root, PathRoot::ArrayLiteral(_)) {
            let value = match from_itself.is_empty() {
                true => value,
                false => Self::carried_from_itself(value, at, from_itself),
            };
            return Some((at, ValuePath::of(PathRoot::Generalized(Box::new(value)))));
        }
        Some((at, value))
    }

    fn assignment_before_noting(
        &self,
        hir: &FileHir,
        offset: TextSize,
        name: &str,
        never: crate::walk::NeverReturns<'_>,
        asserts: crate::walk::AssertsArguments<'_>,
        fixed: &mut FixedPoint,
    ) -> Option<(TextSize, ValuePath)> {
        let mut certain: Option<(TextSize, ExprId, Vec<phrost_model::Name>)> = None;
        // Where the certain write ends, for the join below: see `maybe_written`'s `settled`.
        let mut certain_end = None;
        let mut maybe: Vec<MaybeWrite<'_>> = Vec::new();
        let mut written = None;
        let mut created: Option<TextSize> = None;
        // Whether every path to the read ran an element write -- see where `created` is read.
        let mut created_on_every_path = false;
        // Every element write before the read, with whether every path ran it -- see where a
        // certain `= null` is read.
        let mut elements: Vec<(TextSize, bool)> = Vec::new();
        let mut into_elements: Vec<MaybeWrite<'_>> = Vec::new();
        // Where each write of the whole name above the read stands, on this pass: a pass unrolled
        // from a write below hands its value to the read only if none of them is in between.
        let mut rewritten: Vec<TextSize> = Vec::new();

        // The body's writes through this name, from the facts derived once for the file, each with
        // how surely it ran before the position -- rather than a walk of the whole body per lookup.
        let facts = BodyFacts::of(hir);

        // A name a closure took by reference is written where this cannot see: the write is in the
        // closure's own body and runs whenever whoever holds it decides. `$found = NULL;` beside a
        // `use (&$found)` therefore says nothing about what `$found` holds afterwards, and reading
        // the visible assignment alone answered *definitely null* -- 69 reports on one library, on
        // the commonest way a test captures what a callback was handed.
        if facts.captured_by_reference_in(self.body(), name, offset) {
            return None;
        }
        for site in facts.writes_that_may_root_at(self.body(), Some(name)) {
            if !site.rooted_at(name) {
                continue;
            }
            // A write the position is inside, *or at the very end of*, has not happened yet: the
            // second is `$foobar = $foobar->meth` with the cursor after `meth` and nothing typed
            // after it, where reading the write as done resolves the name through its own
            // unfinished value and answers nothing.
            //
            // Below it, a loop is the one thing that brings control back round -- see
            // `BodyFacts::carried_from`, which is where that direction is decided.
            // Whether the write comes round a loop to the position rather than running before it on
            // the same pass: below it, or above it in an arm the position is not in.
            let mut carried_round = site.range.end() >= offset;
            // A write the position is *inside* reads the name in its own value -- `$alt = 'b' ===
            // $alt ? '' : 'b'` -- so what it wrote on the pass before is a fixed point, never a
            // value to join: it only says the name's value is not the one it started the loop
            // with. And only a write of the whole name; one into a slot of it is the record
            // layer's.
            if site.range.start() <= offset && site.range.end() >= offset {
                let whole = match hir.expr(site.expr) {
                    ExprData::Assign { target, .. } | ExprData::CompoundAssign { target, .. } => {
                        matches!(bound_by(hir, *target), Some(bound @ Bound::Whole(_)) if bound.name().as_str() == name)
                    }
                    _ => false,
                };
                if whole && let Some(from) = facts.carried_from(hir, site, offset, never) {
                    fixed.reached = true;
                    // Its own pass too: `$text = preg_replace($rule, '', $text)` hands itself the
                    // null the pass before may have made. The view reads one pass and no more.
                    if let Some(pass) = Self::made_from_itself(hir, site.expr, name, from)
                        && !facts.in_a_condition(hir, self.body(), site.range)
                        && !facts.settled_after(hir, self.body(), site, from, name)
                    {
                        fixed.passes.push(pass);
                    }
                }
                continue;
            }
            let reach = match site.range.end() >= offset {
                true => match facts.carried_from(hir, site, offset, never) {
                    // A write whose value depends on anything the loop also writes is a fixed
                    // point rather than a value arriving from the pass before. `$input =
                    // substr($input, 3)` depends on itself; `$dir = $renamed . SEP` beside
                    // `$renamed = substr_replace($dir, ...)` depends on itself one variable away.
                    // Joining either resolves the name through the loop again until the budget
                    // stops, which widens a step at a time and ends in the union of everything the
                    // name ever holds -- 95 findings on WordPress and Symfony, every one of them a
                    // line that runs.
                    //
                    // What a carried write *is* for is a value the loop settles independently:
                    // `$lowest = $grade` takes the loop's own target, which the header binds and no
                    // write in the body touches.
                    Some(from)
                        if Self::depends_on_the_loop(hir, facts, self.body(), site.expr, name) =>
                    {
                        fixed.reached = true;
                        if let Some(pass) = Self::made_from_itself(hir, site.expr, name, from)
                            && !facts.in_a_condition(hir, self.body(), site.range)
                            && !facts.settled_after(hir, self.body(), site, from, name)
                        {
                            fixed.passes.push(pass);
                        }
                        continue;
                    }
                    Some(from) => Reach::Possible(from),
                    None => continue,
                },
                false => match facts.reach_of(hir, site, offset, never) {
                    Some(reach) => reach,
                    // Not on this pass, and perhaps on the next: see `carried_from_above`. The
                    // same fixed-point rule as a write below.
                    None => match facts.carried_from_above(hir, site, offset, never) {
                        Some(from)
                            if Self::depends_on_the_loop(
                                hir,
                                facts,
                                self.body(),
                                site.expr,
                                name,
                            ) =>
                        {
                            fixed.reached = true;
                            if let Some(pass) = Self::made_from_itself(hir, site.expr, name, from)
                                && !facts.in_a_condition(hir, self.body(), site.range)
                                && !facts.settled_after(hir, self.body(), site, from, name)
                            {
                                fixed.passes.push(pass);
                            }
                            continue;
                        }
                        Some(from) => {
                            carried_round = true;
                            Reach::Possible(from)
                        }
                        None => continue,
                    },
                },
            };
            let (expr, range) = (site.expr, site.range);
            let (ExprData::Assign { target, .. } | ExprData::CompoundAssign { target, .. }) =
                hir.expr(expr)
            else {
                continue;
            };
            // `[$a, $b] = $row` writes through no variable of its own, so `bound_by` answers
            // nothing for it and the slot each name took is what settles the value.
            let Some(bound) = bound_by(hir, *target) else {
                let Some(slot) = destructured_slot(hir, *target, name) else {
                    continue;
                };
                written.get_or_insert_with(|| bound_name(hir, *target, name));
                if !carried_round {
                    rewritten.push(range.start());
                }
                match reach {
                    Reach::Certain => {
                        if certain
                            .as_ref()
                            .is_none_or(|(start, _, _)| *start < range.start())
                        {
                            certain = Some((range.start(), expr, slot));
                            certain_end = Some(range.end());
                        }
                    }
                    Reach::Possible(since) => maybe.push(MaybeWrite {
                        at: range.start(),
                        expr,
                        site,
                        since,
                        slot,
                        carried: carried_round,
                        repeated: facts.skipped_a_loop(site, offset),
                        ends: facts.branch_of(site, offset),
                        same_pass: facts.same_pass(site, offset),
                        into_element: false,
                    }),
                }
                continue;
            };
            if bound.name().as_str() != name {
                continue;
            }
            written.get_or_insert_with(|| bound.name().clone());
            if !carried_round && matches!(bound, Bound::Whole(_)) {
                rewritten.push(range.start());
            }
            match bound {
                // The assignment itself, not its right-hand side: a `/** @var T $x */` above it
                // is recorded on the assignment, and reading only the value would step past it.
                Bound::Whole(_) => match reach {
                    Reach::Certain => {
                        if certain
                            .as_ref()
                            .is_none_or(|(start, _, _)| *start < range.start())
                        {
                            certain = Some((range.start(), expr, Vec::new()));
                            certain_end = Some(range.end());
                        }
                    }
                    Reach::Possible(since) => maybe.push(MaybeWrite {
                        at: range.start(),
                        expr,
                        site,
                        since,
                        slot: Vec::new(),
                        carried: carried_round,
                        repeated: facts.skipped_a_loop(site, offset),
                        ends: facts.branch_of(site, offset),
                        same_pass: facts.same_pass(site, offset),
                        into_element: false,
                    }),
                },
                // Earliest, not latest: an element write is the weaker claim, and the one that
                // counts is the write that brought the variable into being -- which a write carried
                // round a loop never is. `foreach ($places as $value) { ... $value['name'] ??= $key;
                // }` says the name holds an array *after* that line, and reading it as what created
                // the variable answered `array` above it, over the `instanceof` guard that had just
                // said otherwise.
                // A write carried round the loop is not first by definition, so it is left out
                // rather than competing for the earliest.
                Bound::Element(_) if range.start() <= offset => {
                    if created.is_none_or(|start| range.start() < start) {
                        created = Some(range.start());
                    }
                    created_on_every_path |= matches!(reach, Reach::Certain);
                    elements.push((range.start(), matches!(reach, Reach::Certain)));
                    if let Reach::Possible(since) = reach
                        && !carried_round
                        && Self::under_a_test_of(hir, facts, self.body(), range.start(), name)
                    {
                        into_elements.push(MaybeWrite {
                            at: range.start(),
                            expr,
                            site,
                            since,
                            slot: Vec::new(),
                            carried: false,
                            repeated: facts.skipped_a_loop(site, offset),
                            ends: facts.branch_of(site, offset),
                            same_pass: facts.same_pass(site, offset),
                            into_element: true,
                        });
                    }
                }
                Bound::Element(_) => {}
            }
        }

        // A write carried round a loop ran on the pass *before*, so anything that rebinds the name
        // between the loop's start and the read has run since -- and then what it wrote is gone
        // rather than joined. Two things do that and both are ordinary: a certain write inside the
        // loop (`$value = $export[$name];` at the top of a `foreach`, read in a `switch` below it,
        // written again in another arm) and the loop's own target (`foreach ($a as &$v)` rebinds
        // `$v` every pass). Without this the join made every such name a union of every shape it
        // ever holds, which is wider than the truth and reported on code that runs.
        // An element write in a branch is a write of the name too, where the name may have been a
        // `null` or a `false`: PHP makes an array of either, so on the path the write ran the name
        // holds no null any more -- `if (!isset($x)) { $x[] = 1; } return $x;` over a `?array` is
        // an array on both paths, and read without the write it kept the null the guard had just
        // replaced. Joined like any conditional write, which is what lets the guard speak for the
        // path that skipped it.
        //
        // Only under a test of the name itself, and only where the name may hold one of the two.
        // Without a test, the path that skipped the write still holds whatever null it held and
        // the join says nothing the binding did not -- while it replaces the binding the slot
        // readers recognise: `$now = parts(); if ($flag) { $now[0] = 5; }` lost the declared
        // `string` its other slots hold.
        if !into_elements.is_empty() && self.may_be_turned_into_an_array(hir, name, &certain) {
            maybe.append(&mut into_elements);
        }

        let rebound = certain
            .as_ref()
            .map(|(at, _, _)| *at)
            .into_iter()
            .chain(self.foreach_binds(hir, offset, name))
            .max();
        if let Some(rebound) = rebound {
            maybe.retain(|write| !write.carried || write.since > rebound);
            // And the same of a pass unrolled from a write of the name's own value: the loop's
            // target is a new value every pass, whatever the pass before made of the old one.
            fixed.passes.retain(|pass| pass.arrives > rebound);
        }
        // Nor through any write between the loop's start and the read, on any path: `if (...) {
        // $part = $m[1]; } else { $part = $m[2]; }` above the read replaced what the pass before
        // left, and joining it made the name the union of three readings, one of them circular.
        fixed
            .passes
            .retain(|pass| !rewritten.iter().any(|at| *at > pass.arrives));

        // A write control had to go through erases anything conditional above it: whichever branch
        // ran, this one ran after.
        if let Some((at, _, _)) = &certain {
            let at = *at;
            maybe.retain(|write| write.at > at);
        }

        // And a write in a condition whose every arm writes again or leaves: nothing it wrote gets
        // past the construct. `elseif (!$attr = $p->getAttributes(X::class)[0] ?? null) {
        // continue; } else { $attr = $attr->newInstance(); }` -- the reflection object is replaced on
        // the one path out, and joining it beside the instance was a union of two values the name
        // never holds together at the read.
        if maybe.len() > 1 {
            let writes = maybe.iter().map(|write| write.expr).collect::<Vec<_>>();
            let superseded = maybe
                .iter()
                .map(|write| {
                    facts.condition_of(write.at).is_some_and(|construct| {
                        facts.writes_fill_every_arm(
                            hir,
                            self.body(),
                            &writes,
                            construct,
                            write.same_pass,
                        )
                    })
                })
                .collect::<Vec<_>>();
            let mut index = 0;
            maybe.retain(|_| {
                index += 1;
                !superseded[index - 1]
            });
        }

        // A conditional write does not replace what the name held, because it may not have run.
        // Returning `None` when one of them cannot be read as a path is deliberate and matches what
        // an unreadable single assignment already did: half a union is not a union, and answering
        // with the operands that happen to be readable would state a claim the code did not make.
        if !maybe.is_empty() {
            let written = written?;
            let mut joined = self.maybe_written(
                hir,
                &maybe,
                offset,
                ValuePath::of(PathRoot::Local(written.clone())),
                Subject::Local(written.as_str()),
                asserts,
            )?;
            // Unless a write every path ran sits inside the construct, before its branches: the
            // assignment in `if (1 === $result = $load($path)) { $result = null; }`. Read where the
            // construct begins, the name was bound by nothing yet -- the skipped path joined
            // nothing, `$result` read as exactly the `null` one branch wrote, and the `instanceof
            // RouteCollection` below it was "always false". Read one past where that write ends
            // instead: still before any branch, so outside every branch guard, and one past because
            // a write the position is at the very end of has not happened yet.
            if let (Some(end), PathRoot::MaybeWritten { before, .. }) =
                (certain_end, &mut joined.1.root)
                && end > *before
            {
                *before = end + TextSize::from(1);
            }
            return Some(joined);
        }
        if let Some((at, expr, slot)) = certain {
            // `$out = null;` and then `$out[] = $dir;` in a loop or a branch: PHP makes an array of
            // a null an element is written to, so past the write the name is an array, and where
            // the write may not have run it is that or the null. Read as the null alone, every
            // `is_array($out)` below such a loop was always false and every `$out` handed on
            // was null. Only over a written `null`, which holds no array the element could have
            // gone into: over an array or a shape the write is the record layer's to fold in.
            if slot.is_empty() && Self::writes_null(hir, expr) {
                let after = elements.iter().filter(|(start, _)| *start > at);
                let array = ValuePath::of(PathRoot::Builtin(BuiltinTy::Array));
                let mut any = false;
                for (start, every_path) in after {
                    if *every_path {
                        return Some((*start, array));
                    }
                    any = true;
                }
                if any {
                    let operands = vec![
                        crate::path::OperandSite {
                            value: destructured_value(hir, expr, &slot)?,
                            at,
                        },
                        crate::path::OperandSite { value: array, at },
                    ];
                    return Some((
                        at,
                        ValuePath::of(PathRoot::EitherOf {
                            operands,
                            unless: crate::path::Unless::Nothing,
                        }),
                    ));
                }
            }
            if slot.is_empty() && crate::path::is_a_static_slot(hir, expr) {
                return Some((at, self.static_entry(hir, expr, name)));
            }
            return Some((at, destructured_value(hir, expr, &slot)?));
        }
        // Nothing assigned the variable itself, so an element write is what created it -- PHP's own
        // rule, and the reason this is a fallback rather than a competitor. All it settles is that
        // the variable holds an array: the value went into a slot, not into the variable.
        //
        // Not for a parameter declared as something that is no array, which bound the name before
        // any write did. `$bag['k'] = 1` on a `Bag $bag` is `offsetSet`, and reading it as the
        // array that created the variable made the next `$bag->count()` a method called on an
        // array. A parameter that may be one keeps the rule -- `?array $options = null` is an array
        // after `$options['x'] = 1` -- and so does an untyped one, since a Drupal hook's `&$form`
        // says it is an array in no other way.
        //
        // Nor for one declared as a sealed shape, which says more than the write does and is kept
        // for the layer that folds writes into a record: `$row['bar'] = 2` on an `array{foo: int}`
        // holds both keys, where the array this answers holds neither.
        //
        // And for a declared parameter, only where every path wrote an element: one written in a
        // branch says nothing about the path that skipped it, where the declaration still stands.
        // `if (\is_array($listener) && isset($listener[0])) { $listener[0] = ...; }` read a
        // `callable|array` as an `array` from there on, and the `$listener instanceof \Closure`
        // below it as always false. An untyped one keeps the rule either way, since the write is
        // the only thing that says what it is.
        //
        // Nor for a superglobal, which the language bound before any line ran: `$_POST[$key] =
        // [...]` in a loop made `$_POST` a bare `array` for the rest of the file, and every
        // `$_POST['sidebar']` read after it the array one element had been given.
        if phrost_model::SUPERGLOBALS.contains(&name) {
            return None;
        }
        if let Some((Some(declared), _, _)) = self.parameter(hir, name)
            && (!Self::admits_an_array(hir, declared)
                || !created_on_every_path
                || matches!(
                    hir.type_ref(declared),
                    phrost_hir::TypeRefData::Shape { open: false, .. }
                ))
        {
            return None;
        }
        let at = created?;
        // Nor for one declared as something that may be a string, where the write is to an offset
        // of the string and leaves it one: `$dsn[3] = '-'` past an `is_string($dsn)` guard on a
        // `mixed` made the DSN an array, and the parser it was handed next a wrong argument. What
        // the parameter held where the write begins is the answer, narrowed by every guard above
        // it -- a `string|array` stays both, and only a bare `mixed` gives up the array it was
        // read as before, which was a guess about a value that may just as well be a string.
        if let Some((Some(declared), _, _)) = self.parameter(hir, name)
            && Self::admits_a_string(hir, declared)
            && let Some(param) = hir
                .param_list(self.params())
                .iter()
                .map(|&id| hir.param(id))
                .find(|param| param.name.as_str() == name)
        {
            let before = crate::path::OperandSite {
                value: ValuePath::of(PathRoot::Local(param.name.clone())),
                at,
            };
            return Some((
                at,
                ValuePath::of(PathRoot::EitherOf {
                    operands: vec![before],
                    unless: crate::path::Unless::Nothing,
                }),
            ));
        }
        Some((at, ValuePath::of(PathRoot::Builtin(BuiltinTy::Array))))
    }

    /// Whether a written type leaves room for a string, whose offsets an element write sets.
    fn admits_a_string(hir: &FileHir, ty: phrost_hir::TypeRefId) -> bool {
        use phrost_hir::TypeRefData;
        match hir.type_ref(ty) {
            TypeRefData::Builtin(builtin) => {
                matches!(builtin, BuiltinTy::String | BuiltinTy::Mixed)
            }
            TypeRefData::Nullable(inner) => Self::admits_a_string(hir, *inner),
            TypeRefData::Union(parts) => hir
                .type_ref_list(*parts)
                .iter()
                .any(|&part| Self::admits_a_string(hir, part)),
            _ => false,
        }
    }

    /// Whether an assignment writes a literal `null`: `$out = null` and the inner half of
    /// `$path = $out = null`.
    pub(super) fn writes_null(hir: &FileHir, assignment: ExprId) -> bool {
        let ExprData::Assign { value, .. } = hir.expr(assignment) else {
            return false;
        };
        matches!(
            hir.expr(*value),
            ExprData::Literal {
                kind: phrost_hir::body::LiteralKind::Null,
                ..
            }
        )
    }

    /// Whether a written type leaves room for an array: `array`, `iterable`, `mixed`, or a union or
    /// nullable holding one of them. A class name does not, whatever it implements.
    /// Whether an element write may change what kind of value the name holds: the binding it
    /// writes into may be a `null` or a `false`, which PHP replaces with an array.
    ///
    /// Read off the syntax, because the type is not this layer's: a parameter declared with a
    /// null or a false in it, or an assignment of anything but a literal array, a literal `null`
    /// (whose element writes the certain write's own rule reads) or a static. An untyped parameter
    /// is left out -- a Drupal hook's `&$form` is written into on every other line, and nothing it
    /// is handed is a null.
    fn may_be_turned_into_an_array(
        &self,
        hir: &FileHir,
        name: &str,
        certain: &Option<(TextSize, ExprId, Vec<phrost_model::Name>)>,
    ) -> bool {
        let Some((_, expr, slot)) = certain else {
            return matches!(
                self.parameter(hir, name),
                Some((Some(declared), _, _)) if Self::admits_a_sentinel(hir, declared)
            );
        };
        if !slot.is_empty()
            || Self::writes_null(hir, *expr)
            || crate::path::is_a_static_slot(hir, *expr)
        {
            return false;
        }
        let ExprData::Assign { value, .. } = hir.expr(*expr) else {
            return false;
        };
        !matches!(hir.expr(*value), ExprData::ArrayLiteral { .. })
    }

    /// Whether an `if`, `while` or `for` condition that holds at `at` asks whether the name is
    /// empty: `$x === null`, `isset($x)`, `empty($x)`, `$x === false` or `!$x`, either way round.
    ///
    /// Only those, because only a test of the value itself can have found the null a write then
    /// replaces. `isset($seen[$k])` tests one of its elements and says the name is an array
    /// already, and `count($parts = explode(...))` reads it without testing it at all -- and the
    /// join stands in for the binding the slot readers recognise, so beside such a test a write
    /// of a `?string` into one slot read back as the string it replaced.
    fn under_a_test_of(
        hir: &FileHir,
        facts: &BodyFacts,
        body: phrost_hir::BodyId,
        at: TextSize,
        name: &str,
    ) -> bool {
        let is_the_name = |expr: ExprId| matches!(hir.expr(expr), ExprData::Variable { name: one, .. } if one.as_str() == name);
        facts.if_guards_at(body, at).any(|guard| {
            let mut tests = false;
            crate::walk::visit_expression(hir, guard.condition, &mut |hir, expr| {
                tests = tests
                    || match hir.expr(expr) {
                        ExprData::NullTest { value, .. }
                        | ExprData::BoolTest {
                            value,
                            expected: false,
                            ..
                        }
                        | ExprData::Not { value, .. } => is_the_name(*value),
                        _ => false,
                    };
            });
            tests
        })
    }

    /// Whether a declared type has a `null` or a `false` among what it admits.
    fn admits_a_sentinel(hir: &FileHir, ty: phrost_hir::TypeRefId) -> bool {
        use phrost_hir::TypeRefData;
        match hir.type_ref(ty) {
            TypeRefData::Nullable(_) => true,
            TypeRefData::Builtin(builtin) => {
                matches!(
                    builtin,
                    BuiltinTy::Null | BuiltinTy::False | BuiltinTy::Bool
                )
            }
            TypeRefData::Union(parts) => hir
                .type_ref_list(*parts)
                .iter()
                .any(|&part| Self::admits_a_sentinel(hir, part)),
            _ => false,
        }
    }

    pub(super) fn admits_an_array(hir: &FileHir, ty: phrost_hir::TypeRefId) -> bool {
        use phrost_hir::TypeRefData;
        match hir.type_ref(ty) {
            TypeRefData::Builtin(builtin) => matches!(
                builtin,
                BuiltinTy::Array | BuiltinTy::Iterable | BuiltinTy::Mixed
            ),
            TypeRefData::Nullable(inner) => Self::admits_an_array(hir, *inner),
            TypeRefData::Union(parts) => hir
                .type_ref_list(*parts)
                .iter()
                .any(|&part| Self::admits_an_array(hir, part)),
            TypeRefData::Generic { base, .. } => Self::admits_an_array(hir, *base),
            TypeRefData::Named(_) | TypeRefData::Intersection(_) | TypeRefData::Relative(_) => {
                false
            }
            _ => true,
        }
    }

    /// Whether what an assignment to `name` writes depends on `name` itself, through the
    /// assignments the same body makes.
    ///
    /// The target is not part of the answer -- what is read is the *value*. `$x = $x->next()`
    /// depends on itself, `$dir = $renamed . SEP` depends on `$dir` where a line beside it writes
    /// `$renamed = substr_replace($dir, ...)`, and `$lowest = $grade` depends on the loop's own
    /// target, which the header binds and no assignment touches.
    ///
    /// Through the name, and not through any name the body writes. `$best = ['ts' => $ts]` beside
    /// `$ts = $row['ts']` reads a name the loop writes and is no fixed point -- `$ts` arrives from
    /// the loop's target, whatever `$best` held -- and refusing it left the value before the loop
    /// as the whole answer: `$best = [];` read as only ever `array{}`, and the key the loop wrote
    /// as impossible. Read as a cycle, it is what the rule was written for: each pass reads what
    /// the last wrote, the name resolves through the loop again until the budget stops, and the
    /// union widens a step at a time.
    ///
    /// Assignments only, and in this body only. A name the *header* binds is exactly the stable one
    /// a carried write is for, and a name written in a nested closure belongs to that scope. A
    /// write with no variable under it -- a static property -- is not followed, since nothing the
    /// loop reads can name it back.
    /// What a `static` holds where it is declared: the initialiser on the first call, and on every
    /// later one whatever the call before assigned -- so the initialiser, or `null` without one,
    /// beside every value the body writes to the whole name.
    ///
    /// That is what keeps the two common shapes right at once. The lazy singleton, `static $v; if
    /// (!$v) { $v = new Validator(); }`, is `?Validator` on entry and a `Validator` past the guard;
    /// the run-once flag, `static $done = FALSE; ... $done = TRUE;`, is a `bool` and never the
    /// `false` the initialiser alone said -- which made its `if ($done)` a condition that cannot
    /// hold.
    ///
    /// A write that reads the name itself -- `$n++`, `$total += ...`, `$all = $all + $more` -- is a
    /// fixed point rather than a value, so the initialiser stands as its kind for it, the rule the
    /// loop's carried writes follow. A write into an element makes the slot an array of things this
    /// does not list. And a write nothing can read makes the whole answer `mixed`, which is what
    /// PHPStan reads every static as -- as is a scope an `include` or an `extract` can write into.
    ///
    /// # A `null` initialiser, or none, beside a body that fills the slot
    ///
    /// Is read as "not computed yet" and left out, and that is a decision rather than a proof. On
    /// the first call the slot really is null, and what keeps a read of it safe is a guard on
    /// *another* static set in the same block -- ID3's seven lookup tables behind one `empty()`,
    /// WordPress's texturizer behind one `isset()` -- a correlation between variables nothing here
    /// can see. Kept, the null was a finding at each of those reads, on code that runs; dropped,
    /// what the slot holds is still every value the body writes, which is what a reader wants from
    /// `$validator->` and what keeps `static $v = null; $v ??= curl_version();` the `array|false`
    /// it is. An initialiser that says something -- `FALSE`, `0`, `[]` -- is a value the slot
    /// really starts from, and stays.
    fn static_entry(&self, hir: &FileHir, slot: ExprId, name: &str) -> ValuePath {
        let mixed = || ValuePath::of(PathRoot::Builtin(BuiltinTy::Mixed));
        let ExprData::Assign { value, range, .. } = hir.expr(slot) else {
            return mixed();
        };
        if crate::occurrences::hides_variables(hir, self) {
            return mixed();
        }
        let initialiser = match hir.expr(*value) {
            ExprData::Unmodelled { inner, .. } => hir.expr_list(*inner).first().copied(),
            _ => None,
        };
        let not_computed_yet = initialiser.is_none_or(|initialiser| {
            matches!(
                hir.expr(initialiser),
                ExprData::Literal {
                    kind: phrost_hir::body::LiteralKind::Null,
                    ..
                }
            )
        });
        let initial = match initialiser {
            Some(initialiser) => match crate::path::path_of(hir, initialiser) {
                Some(path) => path,
                None => return mixed(),
            },
            None => ValuePath::of(PathRoot::Builtin(BuiltinTy::Null)),
        };

        let facts = BodyFacts::of(hir);
        let mut written: Vec<crate::path::OperandSite> = Vec::new();
        let mut stepped = false;
        let mut through_elements = false;
        for site in facts.writes_that_may_root_at(self.body(), Some(name)) {
            if !site.rooted_at(name) || site.expr == slot {
                continue;
            }
            let whole = match hir.expr(site.expr) {
                ExprData::Assign { target, .. } | ExprData::CompoundAssign { target, .. } => {
                    matches!(bound_by(hir, *target), Some(bound @ Bound::Whole(_)) if bound.name().as_str() == name)
                }
                _ => false,
            };
            if !whole {
                through_elements = true;
                continue;
            }
            // `$v ??= fetch()` keeps what the slot held unless that was null, and otherwise puts
            // in what the right-hand side gives -- which is one more value the slot holds.
            if let ExprData::Assign {
                operator: phrost_hir::body::AssignOp::Coalesce,
                value,
                ..
            } = hir.expr(site.expr)
            {
                let Some(fallback) = crate::path::path_of(hir, *value) else {
                    return mixed();
                };
                written.push(crate::path::OperandSite {
                    value: fallback,
                    at: site.range.start(),
                });
                continue;
            }
            if Self::depends_on_the_loop(hir, facts, self.body(), site.expr, name) {
                stepped = true;
                continue;
            }
            let Some(value) = destructured_value(hir, site.expr, &[]) else {
                return mixed();
            };
            written.push(crate::path::OperandSite {
                value,
                at: site.range.start(),
            });
        }

        let filled = !written.is_empty() || through_elements || stepped;
        let initial = match stepped {
            true => ValuePath::of(PathRoot::Generalized(Box::new(initial))),
            false => initial,
        };
        let mut operands = Vec::new();
        if !(not_computed_yet && filled) {
            operands.push(crate::path::OperandSite {
                value: initial,
                at: range.start(),
            });
        }
        operands.extend(written);
        if through_elements {
            operands.push(crate::path::OperandSite {
                value: ValuePath::of(PathRoot::Builtin(BuiltinTy::Array)),
                at: range.start(),
            });
        }
        match operands.len() {
            0 => mixed(),
            1 => operands.pop().map_or_else(mixed, |operand| operand.value),
            _ => ValuePath::of(PathRoot::EitherOf {
                operands,
                unless: crate::path::Unless::Nothing,
            }),
        }
    }

    fn carried_from_itself(
        before: ValuePath,
        at: TextSize,
        passes: Vec<UnrolledPass>,
    ) -> ValuePath {
        ValuePath::of(PathRoot::CarriedFromItself {
            before: Box::new(before),
            at,
            passes: passes
                .into_iter()
                .map(|pass| crate::path::OperandSite {
                    value: pass.value,
                    at: pass.at,
                })
                .collect(),
        })
    }

    /// What a plain assignment to `name` writes, with where it stands and where the pass it hands
    /// its value to is arrived at, when its value reads `name` itself -- the write
    /// [`Self::assignment_before`] unrolls one pass of.
    fn made_from_itself(
        hir: &FileHir,
        assignment: ExprId,
        name: &str,
        arrives: TextSize,
    ) -> Option<UnrolledPass> {
        let ExprData::Assign {
            operator: phrost_hir::body::AssignOp::Plain,
            target,
            value,
            range,
            ..
        } = hir.expr(assignment)
        else {
            return None;
        };
        let ExprData::Variable { name: written, .. } = hir.expr(*target) else {
            return None;
        };
        if written.as_str() != name {
            return None;
        }
        let mut reads = false;
        crate::walk::visit_expression(hir, *value, &mut |hir, expr| {
            reads = reads
                || matches!(hir.expr(expr), ExprData::Variable { name: one, .. } if one.as_str() == name);
        });
        if !reads {
            return None;
        }
        Some(UnrolledPass {
            arrives,
            at: range.start(),
            value: crate::path::path_of(hir, *value)?,
            name: written.clone(),
        })
    }

    pub(super) fn depends_on_the_loop(
        hir: &FileHir,
        facts: &BodyFacts,
        body: phrost_hir::BodyId,
        assignment: ExprId,
        name: &str,
    ) -> bool {
        // A compound assignment reads the very name it writes, so a pass's write is what the
        // next pass reads: `$total += $row->amount` is a fixed point, never a value arriving whole.
        // And so does `??=`, whose value is what the name held unless that was null.
        if matches!(
            hir.expr(assignment),
            ExprData::CompoundAssign { .. }
                | ExprData::Assign {
                    operator: phrost_hir::body::AssignOp::Coalesce,
                    ..
                }
        ) {
            return true;
        }
        let ExprData::Assign { value, .. } = hir.expr(assignment) else {
            return false;
        };
        let mut read: Vec<Box<str>> = Vec::new();
        crate::walk::visit_expression(hir, *value, &mut |hir, expr| {
            if let ExprData::Variable { name: one, .. } = hir.expr(expr) {
                read.push(one.as_str().into());
            }
        });
        let mut seen: Vec<Box<str>> = Vec::new();
        while let Some(one) = read.pop() {
            if &*one == name {
                return true;
            }
            if seen.contains(&one) {
                continue;
            }
            read.extend(facts.read_by_writes_of(hir, body, &one).iter().cloned());
            seen.push(one);
        }
        false
    }
}

/// What the lookup learned about writes the loop makes from the name's own value: that there is
/// one, and the passes of those that can be unrolled -- see [`Scope::assignment_before`].
#[derive(Default)]
pub(super) struct FixedPoint {
    reached: bool,
    passes: Vec<UnrolledPass>,
}

/// One pass of a loop's write of a name from its own value, unrolled -- see
/// [`Scope::assignment_before`].
pub(super) struct UnrolledPass {
    /// Where the pass the write hands its value to is arrived at: the loop's start.
    arrives: TextSize,
    /// Where the write stands, which is where its value is read.
    at: TextSize,
    value: ValuePath,
    name: phrost_model::Name,
}
