//! What a body's facts answer about writes and guards: which declarations reach a position, the
//! writes within a span or rooted at a name, and the guards that hold where.

use super::*;

impl BodyFacts {
    /// The facts for this file's revision, derived on the first ask.
    pub(crate) fn of(hir: &FileHir) -> &Self {
        hir.derived(Derived::BodyFacts, Self::build)
    }

    /// The declarations whose reach holds `offset`, in the order [`Self::declarations`] lists them.
    ///
    /// Asked per position resolved, and a file of seven hundred test methods made the whole list
    /// the most expensive thing a check did. The reaches nest, so every one holding the offset is
    /// an ancestor of the last to start before it: that one's chain of parents is the whole answer.
    pub(crate) fn declarations_reaching(&self, offset: TextSize) -> Vec<&Declaration> {
        match self.reaches.holding(offset) {
            Some(found) => found
                .map(|index| &self.declarations[index as usize])
                .collect(),
            None => self
                .declarations
                .iter()
                .filter(|declaration| {
                    declaration
                        .reach
                        .is_some_and(|reach| reach.contains_inclusive(offset))
                })
                .collect(),
        }
    }

    /// Builds the nesting index over the declarations' reaches.
    pub(super) fn index_reaches(&mut self) {
        self.reaches = crate::range_nest::RangeNest::of(
            self.declarations
                .iter()
                .map(|declaration| declaration.reach),
        );
    }

    /// The assignments in `body` that lie inside `range`, found by position rather than by reading
    /// every one.
    ///
    /// Asked once per statement by the narrowing that walks a branch, and the body's write list is
    /// every assignment in it -- so a long procedural function read thousands of writes per statement
    /// of every branch, which was most of what checking WordPress's `class-wp-query.php` cost.
    pub(crate) fn writes_within(
        &self,
        body: BodyId,
        range: TextRange,
    ) -> impl Iterator<Item = &WriteSite> {
        let one = self.body(body);
        let (writes, order): (&[WriteSite], &[u32]) =
            one.map_or((&[], &[]), |one| (&one.writes, &one.writes_by_start));
        let first =
            order.partition_point(|&index| writes[index as usize].range.start() < range.start());
        order[first..]
            .iter()
            .map(move |&index| &writes[index as usize])
            .take_while(move |site| site.range.start() < range.end())
            .filter(move |site| range.contains_range(site.range))
    }

    /// The innermost statement of `body` holding `offset`: the last, in the statement walk's order,
    /// of those whose range holds it -- the answer a walk of every statement gives, without it.
    pub(crate) fn innermost_statement(
        &self,
        hir: &FileHir,
        body: BodyId,
        offset: TextSize,
    ) -> Option<StmtId> {
        let one = self.body(body)?;
        match one.statement_spans.holding(offset) {
            Some(holding) => holding.last().map(|index| one.statements[index as usize]),
            None => one
                .statements
                .iter()
                .rev()
                .copied()
                .find(|&id| hir.stmt(id).range().contains_inclusive(offset)),
        }
    }

    /// Whether any `foreach` in `body` could bind `name` -- no, for nearly every name asked.
    ///
    /// The loop walks are asked per read of a local and walked the body to answer; a superset
    /// written down once lets them stop before starting.
    pub(crate) fn foreach_may_bind(&self, body: BodyId, name: &str) -> bool {
        self.body(body).is_some_and(|one| {
            one.foreach_names
                .binary_search_by(|known| (**known).cmp(name))
                .is_ok()
        })
    }

    /// Whether any `foreach` in `body` iterates `name` by reference -- `foreach ($name as &$v)`.
    ///
    /// Asked per read of a local, and almost always no, so written down once rather than walked.
    pub(crate) fn iterated_by_reference(&self, body: BodyId, name: &str) -> bool {
        self.body(body).is_some_and(|one| {
            one.by_reference_subjects
                .binary_search_by(|known| (**known).cmp(name))
                .is_ok()
        })
    }

    /// The `@var` statements in `body`, in the order the statement walk meets them.
    ///
    /// Asked per read of a local -- is there an annotation above this position -- and it walked the
    /// body's statements to find out. A body writes a handful.
    pub(crate) fn annotations(&self, body: BodyId) -> &[(Name, TextSize, phrost_hir::TypeRefId)] {
        self.body(body).map_or(&[], |one| &one.annotations)
    }

    /// The writes [`WriteSite::rooted_at`] would accept for `root`, in the body's own order: those
    /// rooted at it and those rooted at nothing. `None` is every write.
    ///
    /// The readers that walk a body's writes for one name asked `rooted_at` of every write in it,
    /// per read of the name; this hands them the same sequence without the ones it would refuse.
    /// Every variable a call in the body fills by reference, as lowering read it off the call:
    /// `preg_match($p, $s, $m)` writes `$m` as surely as `$m = ...` would, and unlike a call whose
    /// parameter only the callee can say is by reference, this one ranks beside the assignments.
    pub(crate) fn written_back(&self, body: BodyId) -> &[WriteSite] {
        self.body(body)
            .map_or(&[], |one| one.written_back.as_slice())
    }

    /// Whether `name` is written somewhere in `body` the readers of what went into its slots do not
    /// look -- under a reference taken of it, or in a destructuring's slot -- so that what it was
    /// bound to is not all it can hold. A prefilter, and a superset: a name is in it however it is
    /// reached.
    pub(crate) fn written_unseen(&self, body: BodyId, name: &str) -> bool {
        self.body(body).is_some_and(|one| {
            one.written_unseen
                .binary_search_by(|known| (**known).cmp(name))
                .is_ok()
        })
    }

    /// Every variable handed to a call in the body as an argument of its own: the calls that *may*
    /// write it, since whether the parameter is by reference is the callee's to say and nothing at
    /// this layer can look it up.
    /// Every variable read by the values `body` assigns to `name`: `$dir = $renamed . SEP` reads
    /// `$renamed`, and `$n += $step` reads `$n` and `$step`. What the writes a loop carries ask,
    /// through each other, without walking an expression per question.
    pub(crate) fn read_by_writes_of(&self, hir: &FileHir, body: BodyId, name: &str) -> &[Box<str>] {
        let Some(one) = self.body(body) else {
            return &[];
        };
        one.reads_by_root
            .get_or_init(|| {
                let mut reads: std::collections::HashMap<Box<str>, Vec<Box<str>>> =
                    std::collections::HashMap::new();
                for site in &one.writes {
                    let Some(root) = &site.root else {
                        continue;
                    };
                    let read = match hir.expr(site.expr) {
                        ExprData::Assign { value, .. } => *value,
                        ExprData::CompoundAssign { .. } => site.expr,
                        _ => continue,
                    };
                    let names = reads.entry(root.as_str().into()).or_default();
                    visit_expression(hir, read, &mut |hir, expr| {
                        if let ExprData::Variable { name, .. } = hir.expr(expr) {
                            names.push(name.as_str().into());
                        }
                    });
                }
                for names in reads.values_mut() {
                    names.sort_unstable();
                    names.dedup();
                }
                reads
            })
            .get(name)
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn handed_over(&self, body: BodyId) -> &[WriteSite] {
        self.body(body)
            .map_or(&[], |one| one.handed_over.as_slice())
    }

    /// Every method call written in the body, each with the variable under its receiver.
    pub(crate) fn method_calls(&self, body: BodyId) -> &[WriteSite] {
        self.body(body)
            .map_or(&[], |one| one.method_calls.as_slice())
    }

    pub(crate) fn writes_that_may_root_at<'s>(
        &'s self,
        body: BodyId,
        root: Option<&str>,
    ) -> Box<dyn Iterator<Item = &'s WriteSite> + 's> {
        let Some(one) = self.body(body) else {
            return Box::new(std::iter::empty());
        };
        let Some(root) = root else {
            return Box::new(one.writes.iter());
        };
        let rooted = one
            .in_order_by_root
            .get(root)
            .map_or(&[][..], Vec::as_slice);
        let (mut left, mut right) = (rooted.iter().peekable(), one.rootless.iter().peekable());
        Box::new(
            std::iter::from_fn(move || match (left.peek(), right.peek()) {
                (Some(&&a), Some(&&b)) if a < b => left.next(),
                (Some(_), Some(_)) => right.next(),
                (Some(_), None) => left.next(),
                (None, Some(_)) => right.next(),
                (None, None) => None,
            })
            .map(move |&index| &one.writes[index as usize]),
        )
    }

    /// The assignments in `body` rooted at the variable `name`, in the order they start.
    ///
    /// A write with no variable under it is not here, although [`WriteSite::rooted_at`] answers yes
    /// for one: a caller asking for writes *of* a name compares the target to it anyway.
    pub(crate) fn writes_rooted_at(
        &self,
        body: BodyId,
        name: &str,
    ) -> impl DoubleEndedIterator<Item = &WriteSite> {
        let one = self.body(body);
        let writes: &[WriteSite] = one.map_or(&[], |one| &one.writes);
        one.and_then(|one| one.writes_by_root.get(name))
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(move |&index| &writes[index as usize])
    }

    /// Every slot of `name` an `unset(...)` in `body` removes, in the order the reach walk would
    /// visit them.
    pub(crate) fn unsets_rooted_at<'s>(
        &'s self,
        body: BodyId,
        name: &'s str,
    ) -> impl Iterator<Item = &'s WriteSite> + 's {
        self.body(body)
            .map_or(&[][..], |one| &one.unsets)
            .iter()
            .filter(move |site| site.root.as_ref().is_some_and(|root| root.as_str() == name))
    }

    /// Every assignment in `body`, in the order the reach walk would visit them.
    pub(crate) fn writes(&self, body: BodyId) -> &[WriteSite] {
        self.body(body).map_or(&[], |facts| &facts.writes)
    }

    /// Every `if` guard in `body` whose condition is `$flag && ...` or the same with `!$flag`,
    /// in the order the guard walk emitted them. Most bodies have none, which is what lets the
    /// conditional claim cost nothing there.
    pub(crate) fn flag_guards(&self, body: BodyId) -> &[Guard] {
        self.body(body).map_or(&[], |facts| &facts.flag_guards)
    }

    /// Whether `range` is inside the condition of an `if`, a loop or a `for` in `body`: a write
    /// there decides whether what it guards runs, so the guard says more about what it wrote than
    /// the write does.
    pub(crate) fn in_a_condition(&self, hir: &FileHir, body: BodyId, range: TextRange) -> bool {
        self.tested_last
            .iter()
            .any(|(condition, _, _, _)| condition.contains_range(range))
            || self.body(body).is_some_and(|facts| {
                facts
                    .if_guards
                    .iter()
                    .any(|guard| hir.expr(guard.condition).range().contains_range(range))
            })
    }

    /// Whether something below `site`, in the pass of the loop that begins at `loop_start`, has
    /// the last word on what the pass hands on: a later write of the whole name, an `if` below the
    /// write that tests it, or the loop's own condition.
    ///
    /// A pass's write is not all it hands the next pass: `$class = get_parent_class($class); if
    /// (false === $class) { throw ...; }` hands on a class name, and `do { ...; $form =
    /// $form->getParent(); } while (null !== $form);` a form. What such a test leaves is the
    /// question a guard at the end of the pass answers, which an unrolled pass does not ask -- so
    /// beside one the pass is not unrolled at all.
    pub(crate) fn settled_after(
        &self,
        hir: &FileHir,
        body: BodyId,
        site: &WriteSite,
        loop_start: TextSize,
        name: &str,
    ) -> bool {
        let Some((pass, again)) = site.chain.iter().find_map(|&node| match &self.nodes[node] {
            Node::Branch {
                range,
                construct,
                repeats: true,
                again,
                ..
            } if construct.start() == loop_start => Some((*range, *again)),
            _ => None,
        }) else {
            return true;
        };
        let reads = |condition: ExprId| {
            let mut reads = false;
            crate::walk::visit_expression(hir, condition, &mut |hir, expr| {
                reads = reads
                    || matches!(hir.expr(expr), ExprData::Variable { name: one, .. } if one.as_str() == name);
            });
            reads
        };
        let in_the_pass = |condition: TextRange| {
            (condition.start() >= site.range.end() && condition.end() <= pass.end())
                || again.is_some_and(|again| again.contains_range(condition))
        };
        // And a write of the whole name later in the pass is what the pass hands on instead:
        // `$subject = explode($sep, $subject); $subject = $subject[0];` leaves a string, whatever
        // the first of the two made.
        let rewritten = self.writes(body).iter().any(|other| {
            other.range.start() >= site.range.end()
                && other.range.end() <= pass.end()
                && matches!(
                    hir.expr(other.expr),
                    ExprData::Assign { target, .. } | ExprData::CompoundAssign { target, .. }
                        if matches!(hir.expr(*target), ExprData::Variable { name: one, .. } if one.as_str() == name)
                )
        });
        rewritten
            || self
                .tested_last
                .iter()
                .any(|&(range, _, _, condition)| in_the_pass(range) && reads(condition))
            || self.body(body).is_some_and(|facts| {
                facts.if_guards.iter().any(|guard| {
                    in_the_pass(hir.expr(guard.condition).range()) && reads(guard.condition)
                })
            })
    }

    /// Every `if`, `while` and `for` guard in `body` that holds at `offset`, outermost first.
    pub(crate) fn if_guards_at(
        &self,
        body: BodyId,
        offset: TextSize,
    ) -> impl Iterator<Item = Guard> {
        let facts = self.body(body);
        Self::guards_holding(
            facts.map_or(&[][..], |facts| &facts.if_guards),
            facts.map(|facts| &facts.if_guard_spans),
            offset,
        )
    }

    /// The guards whose span holds `offset`, in the order they were emitted: through the nesting
    /// index where the spans nest, and by reading them all where they do not.
    pub(super) fn guards_holding<'g>(
        guards: &'g [Guard],
        spans: Option<&crate::range_nest::RangeNest>,
        offset: TextSize,
    ) -> impl Iterator<Item = Guard> + 'g {
        let nested = spans.and_then(|spans| spans.holding(offset));
        let every = nested.is_none();
        nested
            .into_iter()
            .flatten()
            .map(move |index| guards[index as usize])
            .chain(
                guards
                    .iter()
                    .copied()
                    .filter(move |guard| every && guard.over.contains_inclusive(offset)),
            )
    }

    /// Every `&&`, `||` and ternary guard in `body` whose guarded operand holds `offset`.
    pub(crate) fn operand_guards_at(
        &self,
        body: BodyId,
        offset: TextSize,
    ) -> impl Iterator<Item = Guard> {
        let facts = self.body(body);
        Self::guards_holding(
            facts.map_or(&[][..], |facts| &facts.operand_guards),
            facts.map(|facts| &facts.operand_guard_spans),
            offset,
        )
    }
}
