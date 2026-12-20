//! What an `instanceof` guard or an `assert` call already proved about a value.
//!
//! Only through `&&` and its De Morgan dual through `||`, and only up to the nearest point a branch
//! is guaranteed to leave -- proving more than that would describe code that has not run yet.

use phrost_hir::{
    ExprId, FileHir, StmtId,
    body::{ClassTarget, CompareOp, ExprData, LiteralKind, LogicalOp, NullTestKind, StmtData},
};
use phrost_model::TextSize;

use crate::{
    path::{CallSource, PathRoot, Refused, ValuePath, path_of, same_slot},
    scope::Scope,
    walk::{
        AssertsArguments, NeverReturns, always_leaves, breaks_anywhere, visit_preceding_statements,
    },
};

mod collecting;
mod comparison;
mod direct;
mod flags;
mod passed;
mod past_a_switch;
mod predicates;
mod proved;
mod when;

use collecting::*;
use comparison::*;
use direct::*;
use flags::*;
pub use passed::*;
pub use predicates::*;
pub(crate) use proved::*;

/// How many branches deep a claim may be read from.
///
/// One level is the shape that prompted [`Scope::proved_by_both_ways`] -- a fallback inside a
/// guard's arm -- and a second is a fallback inside a fallback, which one real project writes once.
/// Past that the walk costs more than the answer is worth.
pub(crate) const PROVED_DEPTH: u8 = 3;

impl Scope {
    /// The narrowest `instanceof` guard that holds for `subject` at `offset`, and where it was
    /// written.
    ///
    /// Only through `&&`: `$x instanceof A && $y` proves `$x` is an `A` inside the branch, and
    /// `$x instanceof A || $y` proves nothing. Telling those apart is the whole reason the logical
    /// operators are modelled.
    /// What the path that did *not* enter the branch holding `offset` proves about `subject`.
    ///
    /// The mirror of [`Self::narrowing_at`], and deliberately a second reading of the *condition*
    /// rather than the complement of what entering proved. Those are not the same question and the
    /// difference is `||`: entering `if ($best === NULL || $row->min() < $best->min())` proves
    /// nothing, because either disjunct may be the one that held -- while skipping it proves
    /// `$best !== NULL`, because De Morgan says both halves failed. Every find-the-best loop in PHP
    /// is written that way, and complementing the positive answer said `Unproved` for all of them.
    ///
    /// Only the enclosing `if` guards. A guard whose branch *leaves* holds on both paths, so it is
    /// not something a skipped path can be told apart by, and an operand guard is inside the
    /// condition rather than around the branch.
    pub(crate) fn narrowing_skipping(
        &self,
        hir: &FileHir,
        offset: TextSize,
        subject: Subject<'_>,
        asserts: AssertsArguments<'_>,
    ) -> Option<(TextSize, TextSize, Proved)> {
        let mut found = None;
        let facts = crate::facts::BodyFacts::of(hir);
        for guard in facts.if_guards_at(self.body(), offset) {
            let range = hir.expr(guard.condition).range();
            let flags = Flags {
                scope: self,
                at: range.start(),
                budget: FLAG_DEPTH,
                asserts,
            };
            // Innermost last, exactly as `narrowing_at` ranks them: the nearest branch is the one
            // the write sits in, and the one whose complement describes the path around it.
            if self.voided_by_a_later_write(hir, &guard, subject) {
                continue;
            }
            if let Some(proved) = guard.proves(hir, subject, !guard.positive, flags) {
                found = Some((guard.holds_from(hir), range.start(), proved));
            }
        }

        // And the same for a guard written in the *condition* rather than around the branch.
        // `!$uid && ($uid = $this->uid());` is one statement whose right operand is a write, and
        // the path that skipped it is where `$uid` was already truthy -- which is the whole reason
        // anybody writes the line. Ranked against the enclosing guards by position, as
        // [`Self::narrowing_at`] ranks them.
        for guard in facts.operand_guards_at(self.body(), offset) {
            let range = hir.expr(guard.condition).range();
            let flags = Flags {
                scope: self,
                at: range.start(),
                budget: FLAG_DEPTH,
                asserts,
            };
            if let Some(proved) = guard.proves(hir, subject, !guard.positive, flags)
                && found
                    .as_ref()
                    .is_none_or(|(previous, _, _)| *previous <= range.end())
            {
                found = Some((range.end(), range.start(), proved));
            }
        }
        found
    }

    /// What `condition` proves about `subject` on the arm `positive` selects.
    pub(crate) fn proved_by_condition(
        &self,
        hir: &FileHir,
        condition: ExprId,
        subject: Subject<'_>,
        positive: bool,
        asserts: AssertsArguments<'_>,
    ) -> Option<Proved> {
        let flags = Flags {
            scope: self,
            at: hir.expr(condition).range().start(),
            budget: FLAG_DEPTH,
            asserts,
        };
        proved_about(hir, condition, subject, positive, flags)
    }

    /// [`proved_about`] for a guard enclosing the position, through the reader's memo if it keeps
    /// one -- see [`crate::proved_memo`].
    fn remembered_guard(
        &self,
        hir: &FileHir,
        guard: crate::facts::Guard,
        subject: Subject<'_>,
        hash: Option<u64>,
        flags: Flags<'_>,
    ) -> Option<Proved> {
        let positive = guard.positive;
        let compute = || guard.proves(hir, subject, positive, flags);
        // Keyed by the `case` value where there is one: every arm of a `switch` shares its subject
        // as the condition, and only the value tells them apart.
        let key = guard.against.unwrap_or(guard.condition);
        match (flags.asserts.memo(), hash) {
            (Some(memo), Some(hash)) => {
                memo.guard((self.body(), key, positive), subject, hash, compute)
            }
            _ => compute(),
        }
    }

    /// [`Self::proved_by`] at full depth for a statement before the position, the same way.
    fn remembered_statement(
        &self,
        hir: &FileHir,
        statement: StmtId,
        subject: Subject<'_>,
        hash: Option<u64>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
    ) -> Option<(TextSize, TextSize, Proved)> {
        let compute = || self.proved_by(hir, statement, subject, never, asserts, PROVED_DEPTH);
        // Only an `if`, which is where the cost is -- reading its condition and deciding whether a
        // branch leaves. Anything else answers from its own shape in less than a lookup costs, and
        // remembering those made a Laravel test slower than not remembering at all.
        match (asserts.memo(), hash) {
            (Some(memo), Some(hash)) if matches!(hir.stmt(statement), StmtData::If { .. }) => {
                memo.statement((self.body(), statement), subject, hash, compute)
            }
            _ => compute(),
        }
    }

    pub(crate) fn narrowing_at(
        &self,
        hir: &FileHir,
        offset: TextSize,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
    ) -> Option<(TextSize, ValuePath)> {
        self.narrowing_within(hir, offset, None, subject, never, asserts)
    }

    /// [`Self::narrowing_at`] where control leaves `arm`, read from inside it -- see
    /// `walk::visit_preceding_within` for why the arm's end alone cannot say so.
    pub(crate) fn narrowing_at_arm_end(
        &self,
        hir: &FileHir,
        arm: phrost_model::TextRange,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
    ) -> Option<(TextSize, ValuePath)> {
        self.narrowing_within(hir, arm.end(), Some(arm), subject, never, asserts)
    }

    fn narrowing_within(
        &self,
        hir: &FileHir,
        offset: TextSize,
        inside: Option<phrost_model::TextRange>,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
    ) -> Option<(TextSize, ValuePath)> {
        let mut found = None;
        // The subject's hash for the memo, once for every guard and statement below.
        let hash = asserts.memo().map(|_| subject.hash_key());

        // The guards enclosing the position, from the facts derived once for the file rather than a
        // walk of the body per lookup. Outermost first, as the walk emitted them.
        let facts = crate::facts::BodyFacts::of(hir);
        for guard in facts.if_guards_at(self.body(), offset) {
            let condition = guard.condition;
            let range = hir.expr(condition).range();
            let at = range.start();
            let flags = Flags {
                scope: self,
                at,
                budget: FLAG_DEPTH,
                asserts,
            };
            if self.voided_by_a_later_write(hir, &guard, subject) {
                continue;
            }
            if let Some(proved) = self.remembered_guard(hir, guard, subject, hash, flags) {
                // Innermost last, so a later guard replaces an outer one: two nested `instanceof`
                // on the same name means the inner is the more specific claim.
                found = Some((guard.holds_from(hir), ValuePath::of(proved.root(at))));
            }
        }

        // A guard in the same expression as the use. Checked before the leaving-guard case below so
        // that the position comparison there ranks the two, rather than order of arrival.
        //
        // Several over one span about one subject all hold at once -- the `default` of a `match`
        // is past every value above it -- so each is read about what the one before it left, as a
        // chain of leaving `elseif`s is, rather than the last replacing the rest.
        let mut composing: Option<(phrost_model::TextRange, ExprId)> = None;
        for guard in facts.operand_guards_at(self.body(), offset) {
            let range = hir.expr(guard.condition).range();
            let at = range.start();
            let flags = Flags {
                scope: self,
                at,
                budget: FLAG_DEPTH,
                asserts,
            };
            if let Some(proved) = self.remembered_guard(hir, guard, subject, hash, flags)
                && found
                    .as_ref()
                    .is_none_or(|(previous, _)| *previous <= range.end())
            {
                let proved = match (&found, composing) {
                    (Some((_, before)), Some(span)) if span == (guard.over, guard.condition) => {
                        proved.about(before.clone())
                    }
                    _ => proved,
                };
                found = Some((range.end(), ValuePath::of(proved.root(at))));
                composing = Some((guard.over, guard.condition));
            }
        }

        // A guard whose branch leaves narrows its *siblings*, not its children: after
        // `if (!($x instanceof T)) { return; }` the value is a `T` for the rest of the list. Later
        // wins, as everywhere else, so this is checked after the enclosing guards.
        crate::walk::visit_preceding_within(
            hir,
            hir.body(self.body()).statements,
            offset,
            inside,
            never,
            &mut |hir, statement| {
                if let Some((at, ends, proved)) =
                    self.remembered_statement(hir, statement, subject, hash, never, asserts)
                    && found.as_ref().is_none_or(|(previous, _)| *previous <= ends)
                {
                    found = Some((ends, ValuePath::of(proved.root(at))));
                }
            },
        );

        // A leaving guard conditioned on a flag, where the flag is tested again around the
        // position -- ranked the same way, by where the guard ends.
        if let Some((at, ends, proved)) = self.proved_when(hir, offset, subject, never, asserts)
            && found.as_ref().is_none_or(|(previous, _)| *previous <= ends)
        {
            found = Some((ends, ValuePath::of(proved.root(at))));
        }

        // A write to the value after the guard makes the guard stale, and the write is what holds.
        // `if (isset($this->application)) { return; } $this->application = $manager->load($id);`
        // is one method in a Drupal form class, and reading the guard there says the property is
        // null for the twenty lines that follow the assignment.
        //
        // Only the guard is dropped, not replaced: what the write put there is the declaration's
        // business, and this layer proves things rather than tracking them.
        //
        // Measured from where the guard *ends*, not where it starts, which is the difference between
        // this working and not on the commonest shape there is:
        // `if (($x = $this->find()) && $x instanceof Special)` writes to the subject inside its own
        // condition, so a staleness window opening at the condition's start declared the guard stale
        // before it was finished being read -- and dropped it. The same offset is what ranks a guard
        // against an assignment, and for the same reason: a guard written *around* an assignment is
        // about the value that assignment produced.
        let (ends, _) = found.as_ref()?;
        if self.assigned_between(hir, subject, *ends, offset, never) {
            return None;
        }
        // What a call answered is stale once the object it was asked of is asked to do something
        // else: `assertFalse($user->isActive()); $user->activate(); $user->isActive()` is not the
        // `false` the assertion proved. Only a call on the same receiver, and not another read of
        // a method the subject already calls -- a second `$user->isActive()` changes nothing.
        if let Subject::Expression(path) = subject
            && Self::called_on_between(hir, self.body(), path, *ends, offset, &|hir, call| {
                asserts.mutates(hir, call)
            })
        {
            return None;
        }
        found
    }

    /// Whether a method that `mutates` is called between two positions on the object `path` reads
    /// a method of, other than a method `path` itself calls.
    ///
    /// Any call control may come from, not only one it had to pass: a call that may have run may
    /// have changed what the next one answers, and a narrowing it outlived would be a claim about a
    /// value that may no longer be the one there. A call in a branch that leaves never ran on the
    /// way here -- `if ($jump) { $doc->setJumpMode(null); return; }` changes nothing below it.
    /// And only one that changes something: a getter between --
    /// `assertInstanceOf(User::class, $auth->user()); $auth->check();` -- leaves the next
    /// `$auth->user()` what it was, and reading it as stale reported every such test.
    pub(crate) fn called_on_between(
        hir: &FileHir,
        body: phrost_hir::BodyId,
        path: &ValuePath,
        after: TextSize,
        before: TextSize,
        mutates: &dyn Fn(&FileHir, ExprId) -> bool,
    ) -> bool {
        let Some(first) = path
            .steps
            .iter()
            .position(|step| matches!(step, crate::PathStep::MethodReturn { .. }))
        else {
            return false;
        };
        let receiver = &path.steps[..first];
        let root = match &path.root {
            crate::PathRoot::Local(name) => Some(name.as_str()),
            crate::PathRoot::This => Some("this"),
            _ => None,
        };
        let facts = crate::facts::BodyFacts::of(hir);
        facts
            .method_calls(body)
            .iter()
            .filter(|site| site.range.start() > after && site.range.end() <= before)
            .filter(|site| root.is_none_or(|root| site.rooted_at(root)))
            .filter(|site| {
                let ExprData::MethodCall {
                    receiver: on, name, ..
                } = hir.expr(site.expr)
                else {
                    return false;
                };
                let read = name.as_ref().is_some_and(|name| {
                    path.steps.iter().any(|step| {
                        matches!(step, crate::PathStep::MethodReturn { name: called, .. } if called == name)
                    })
                });
                !read
                    && crate::value_path_of(hir, *on)
                        .is_some_and(|on| on.root == path.root && on.steps.as_slice() == receiver)
            })
            .filter(|site| facts.reach_of(hir, site, before, &|_, _| false).is_some())
            .any(|site| mutates(hir, site.expr))
    }

    /// Whether the subject is written to strictly between two positions.
    ///
    /// Only by a write control had to go through. A write in a branch the position is not on never
    /// happened on the way here, so it cannot have made the guard stale --
    /// `if ($e === NULL) { $e = make(); } else { $e->run(); }` proves non-null in the else, and
    /// counting the then-branch's write here dropped that proof and brought the null back.
    fn assigned_between(
        &self,
        hir: &FileHir,
        subject: Subject<'_>,
        after: TextSize,
        before: TextSize,
        never: NeverReturns<'_>,
    ) -> bool {
        self.written_between(hir, subject, after, before, never, true)
    }

    /// Whether anything may have written `subject` between the two positions, on some path or on
    /// every one.
    ///
    /// What makes a call's claim about a value stale, where [`Self::assigned_between`] is what makes
    /// a guard's: a guard is ranked against the writes by position, so a write in a branch is joined
    /// with what the guard left and the guard still describes the path that skipped it. A call's
    /// claim is applied on top of the binding instead, and once a branch after the call writes the
    /// name the binding *is* that join -- whose path through no write already reads the name past
    /// the call. Applied again, `sort($c); if ($x) { $c = 'a'; } else { $c = 'b'; }` read `$c` as the
    /// array `sort` leaves over both strings written after it.
    /// Whether `guard` holds only where a span written after it left `subject` alone, and that span
    /// writes it -- see [`crate::facts::Guard::voided_by_writes_in`].
    fn voided_by_a_later_write(
        &self,
        hir: &FileHir,
        guard: &crate::facts::Guard,
        subject: Subject<'_>,
    ) -> bool {
        let Some(span) = guard.voided_by_writes_in else {
            return false;
        };
        crate::facts::BodyFacts::of(hir)
            .writes_that_may_root_at(self.body(), subject.written_root())
            .filter(|site| span.contains_range(site.range))
            .any(|site| subject.may_be_written_by(site))
    }

    pub(crate) fn may_be_assigned_between(
        &self,
        hir: &FileHir,
        subject: Subject<'_>,
        after: TextSize,
        before: TextSize,
        never: NeverReturns<'_>,
    ) -> bool {
        self.written_between(hir, subject, after, before, never, false)
    }

    fn written_between(
        &self,
        hir: &FileHir,
        subject: Subject<'_>,
        after: TextSize,
        before: TextSize,
        never: NeverReturns<'_>,
        certain_only: bool,
    ) -> bool {
        let reaches = |reach: Option<crate::reach::Reach>| match reach {
            Some(crate::reach::Reach::Certain) => true,
            Some(crate::reach::Reach::Possible(_)) => !certain_only,
            None => false,
        };
        let mut written = false;

        let facts = crate::facts::BodyFacts::of(hir);
        for site in facts.writes_that_may_root_at(self.body(), subject.written_root()) {
            if !subject.may_be_written_by(site) {
                continue;
            }
            let range = site.range;
            if !(range.start() > after && range.end() <= before) {
                continue;
            }
            if !reaches(facts.reach_of(hir, site, before, never)) {
                continue;
            }
            let ExprData::Assign { target, .. } = hir.expr(site.expr) else {
                continue;
            };
            // The subject or anything it is reached through: `assertNull($user->address);
            // $user = $user->fresh();` leaves a different user's address under the same spelling.
            // A guard's slot already withdraws on such a write (`slot_value`), and the call-statement
            // walk, which asks here, did not -- so the next `$user->address->street` read as the
            // null the assertion proved about the user that was replaced.
            if subject.replaced_by(hir, *target) {
                written = true;
            }
        }
        // A call lowering knows fills the name by reference replaces it as an assignment does:
        // `if (!preg_match($a, $s, $m)) { return; } if (preg_match($b, $s, $m)) {}` -- the first
        // guard is about a value the second call wrote over. Counted from where the call starts,
        // as its by-reference root is read: a guard around the call asks at its condition's start
        // and is about what the call left there.
        for site in facts.written_back(self.body()) {
            if site.range.start() > after
                && site.range.start() <= before
                && subject.replaced_by(hir, site.expr)
                && reaches(facts.reach_of(hir, site, before, never))
            {
                written = true;
            }
        }

        written
    }

    /// What a statement standing before the cursor proves about `subject`.
    ///
    /// Three shapes, all of which say "past this point, the value is a `T`": a guard whose branch
    /// cannot fall through, an `assert`, and an `if` both of whose ways out agree.
    ///
    /// `depth` bounds the last of those, which reads the statements of a branch and so reaches this
    /// again one level in.
    pub(crate) fn proved_by(
        &self,
        hir: &FileHir,
        statement: StmtId,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
        depth: u8,
    ) -> Option<(TextSize, TextSize, Proved)> {
        let range = hir.stmt(statement).range();

        let flags = Flags {
            scope: self,
            at: range.start(),
            budget: FLAG_DEPTH,
            asserts,
        };
        if let Some(proved) = asserted_by_call(hir, statement, subject, flags) {
            return Some((range.start(), range.end(), proved));
        }

        if let Some((at, proved)) = self.proved_by_a_loop_exit(hir, statement, subject, asserts) {
            return Some((at, range.end(), proved));
        }

        if let Some(proved) = self.proved_past_a_switch(hir, statement, subject, never) {
            return Some((range.start(), range.end(), proved));
        }

        let StmtData::If {
            condition,
            then_branch,
            else_branch,
            ..
        } = hir.stmt(statement)
        else {
            return None;
        };

        // `if (!(cond)) { return; }` proves what `cond` does; `if (cond) { ... } else { return; }`
        // proves it as well, from the other side.
        let flags = Flags {
            scope: self,
            at: hir.expr(*condition).range().start(),
            budget: FLAG_DEPTH,
            asserts,
        };
        // Resolved from the statement's start and ranked from its end: what a leaving guard proves
        // holds for its *siblings*, so anything written after the whole `if` is later than it.
        // What the condition proves is asked first, and the order is a measurement rather than a
        // preference: deciding whether a branch leaves may have to resolve a call -- `fail()` is
        // only known to end things by its declaration -- while reading the condition is local. Most
        // guards in a function say nothing about the value being resolved, and this way those cost
        // what they always did.
        // Unless the arm control comes out of writes the value again: `if (!$id) { continue; } else
        // { $id = $id['term_id']; }` proves the array the condition tested, and the code below the
        // `if` holds the key the arm took out of it. A leaving guard is ranked where its statement
        // ends, past that arm, so the write inside it is *earlier* than the guard and the guard
        // would replace it -- `echo $id` read as the array and was reported as printing `Array`.
        // The write is then the binding, and the join it makes already knows the other arm left.
        let rewritten = || {
            self.may_be_assigned_between(
                hir,
                subject,
                hir.expr(*condition).range().end(),
                // One past: the end itself is still inside the statement and in neither arm, so
                // nothing written in an arm reaches it.
                range.end() + TextSize::from(1),
                never,
            )
        };
        if let Some(proved) = proved_about(hir, *condition, subject, false, flags)
            && always_leaves(hir, *then_branch, never)
            && !rewritten()
        {
            // An `elseif` whose branch also leaves proves its own negation too, and the code after
            // the whole chain is past both of them: `if (A) return; elseif (B) die();` leaves
            // neither an A nor a B. Composed rather than ranked, for the reason `and_also` gives --
            // taking whichever claim was stronger would rule out one and forget the other.
            let proved = match self.chained_guard(hir, *else_branch, subject, never, asserts) {
                Some(more) => more.about(ValuePath::of(proved.root(range.start()))),
                None => proved,
            };
            return Some((range.start(), range.end(), proved));
        }
        if let Some(proved) = proved_about(hir, *condition, subject, true, flags)
            && always_leaves(hir, *else_branch, never)
            && !rewritten()
        {
            return Some((range.start(), range.end(), proved));
        }

        // The shape whose guard does not mention the value at all.
        if let Some(proved) =
            self.proved_by_an_empty_collector(hir, statement, subject, never, asserts)
        {
            return Some((range.start(), range.end(), proved));
        }

        // And the shape where the arm comes back out, and what it did before coming out is what
        // the condition's complement says.
        self.proved_by_both_ways(hir, statement, subject, never, asserts, depth)
            .map(|proved| (range.start(), range.end(), proved))
    }

    /// What a loop proves for the code after it: that its condition failed, which is the only way
    /// out of `while ($h === null) { $h = find(); }` and of a `do ... while` that nothing breaks out
    /// of -- `return` and `throw` leave the function, not the loop, and reach nothing after it.
    ///
    /// Read where the condition is, not where the loop starts: there the value is what it held on
    /// the way in joined with what the body wrote (`carried_from`), which is the value the failed
    /// test was about. Read at the loop's start, `$h = null; while ($h === null) { ... }` asks a
    /// value that is exactly null to be not null, and answers nothing. For a `for` only the last
    /// condition decides, as PHP has it; a `for` with none never stops by its condition.
    fn proved_by_a_loop_exit(
        &self,
        hir: &FileHir,
        statement: StmtId,
        subject: Subject<'_>,
        asserts: AssertsArguments<'_>,
    ) -> Option<(TextSize, Proved)> {
        // Nothing about what a call answered: the loop stopped *because* that answer changed, so
        // what the last one said is no claim about the next. Proved anyway, `while ($row = nx())`
        // made every later `nx()` the null that ended the loop -- the one that sends a `do ...
        // while` round again included.
        if let Subject::Expression(path) = subject
            && (matches!(path.root, crate::PathRoot::FunctionReturn { .. })
                || path
                    .steps
                    .iter()
                    .any(|step| matches!(step, crate::PathStep::MethodReturn { .. })))
        {
            return None;
        }
        let (condition, body) = match hir.stmt(statement) {
            StmtData::While {
                condition, body, ..
            } => (*condition, *body),
            StmtData::For {
                conditions, body, ..
            } => (*hir.expr_list(*conditions).last()?, *body),
            _ => return None,
        };
        let at = hir.expr(condition).range().start();
        let flags = Flags {
            scope: self,
            at,
            budget: FLAG_DEPTH,
            asserts,
        };
        let proved = proved_about(hir, condition, subject, false, flags)?;
        // Asked after the condition, which is local and says nothing about this subject in nearly
        // every loop -- the walk of the body is only paid for one that does.
        (!breaks_anywhere(hir, body)).then_some((at, proved))
    }

    /// What an `if` whose arm comes back out proves for the code after it.
    ///
    /// The arm above answers for an arm that *leaves*: after `if (!($app = $this->load($id))) {
    /// return; }` the value is what the condition ruled in. An arm that comes back out proves
    /// nothing on its own -- unless what it does before coming out establishes the same thing the
    /// condition's complement does, which is exactly how a fallback is written:
    ///
    /// ```php
    /// if (!($app = $this->manager->loadActive($id))) {
    ///     if (!($app = $this->manager->loadByUserId($id))) {
    ///         return $this->error();
    ///     }
    /// }
    /// $app->isBulkOrder();
    /// ```
    ///
    /// Both ways out leave `$app` non-null: not taking the outer arm means the first load answered,
    /// and coming back out of it means the second did. Read as two unrelated guards the last line
    /// is a `possibly-null-receiver`, and the inner guard is invisible from below --
    /// `visit_preceding_statements` does not descend into a *completed* branch, which is right in
    /// general and is exactly what this arm supplies for the one case where it is not.
    ///
    /// **Only about null.** The vocabulary has several kinds of claim and "the same claim on both
    /// paths" would need a lattice over them that nothing else here wants; a null is the one a
    /// fallback is written about, and the one that reads as a false positive when it survives.
    fn proved_by_both_ways(
        &self,
        hir: &FileHir,
        statement: StmtId,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
        depth: u8,
    ) -> Option<Proved> {
        let depth = depth.checked_sub(1)?;
        let StmtData::If {
            condition,
            then_branch,
            else_branch,
            ..
        } = hir.stmt(statement)
        else {
            return None;
        };
        // An arm that always leaves is the arm above, and it has already answered.
        if always_leaves(hir, *then_branch, never) {
            return None;
        }

        let taken = self.claim_through(hir, *then_branch, subject, never, asserts, depth)?;
        let skipped = match hir.stmt_list(*else_branch).is_empty() {
            // No `else`, so the path that skipped the arm is the one the condition rules out.
            true => {
                let flags = Flags {
                    scope: self,
                    at: hir.expr(*condition).range().start(),
                    budget: FLAG_DEPTH,
                    asserts,
                };
                proved_about(hir, *condition, subject, false, flags)?
            }
            false => self.claim_through(hir, *else_branch, subject, never, asserts, depth)?,
        };

        match (taken, skipped) {
            (Proved::HoldsKey { of, key }, Proved::HoldsKey { key: other, .. }) if key == other => {
                Some(Proved::HoldsKey { of, key })
            }
            // A key held on one path and not the other leaves what both said about the container.
            (taken, skipped) => match (taken.sentinels_only(), skipped.sentinels_only()) {
                (
                    Proved::NotNull { of, refused: taken },
                    Proved::NotNull {
                        refused: skipped, ..
                    },
                ) => Some(Proved::NotNull {
                    of,
                    // The weaker of the two claims, which is the one both paths make.
                    refused: taken.weaker_of(skipped),
                }),
                _ => None,
            },
        }
    }

    /// What still holds about `subject` at the end of a branch, on the paths that reach it.
    ///
    /// The last thing the branch's own statements prove, which is [`Self::proved_by`] one level in
    /// -- and nothing at all where a write to the subject stands after it. A write is refused
    /// whether or not control had to go through it: a claim and a write nobody can choose between
    /// is the shape `slot_value` withdraws for, and here the claim is one operand of an agreement.
    pub(crate) fn claim_through(
        &self,
        hir: &FileHir,
        branch: lspkit_arena::IdSlice<StmtId>,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
        depth: u8,
    ) -> Option<Proved> {
        let mut found: Option<Proved> = None;
        for &statement in hir.stmt_list(branch) {
            // Before the claim, not after: the write a guard's own condition makes -- the `$app =`
            // inside `if (!($app = ...))` -- is what the guard is about.
            if self.writes_subject(hir, statement, subject) {
                found = None;
            }
            if let Some((_, _, proved)) =
                self.proved_by(hir, statement, subject, never, asserts, depth)
            {
                found = Some(proved);
            }
        }
        found
    }

    /// Whether anything inside `statement` assigns to the subject.
    fn writes_subject(&self, hir: &FileHir, statement: StmtId, subject: Subject<'_>) -> bool {
        let range = hir.stmt(statement).range();
        let facts = crate::facts::BodyFacts::of(hir);
        facts.writes_within(self.body(), range).any(|site| {
            subject.may_be_written_by(site)
                && matches!(hir.expr(site.expr), ExprData::Assign { target, .. } if subject.is(hir, *target))
        })
    }

    /// What a collector nobody filled proves about the values that would have filled it.
    ///
    /// ```php
    /// $errors = [];
    /// if ($shipping === NULL) {
    ///     $errors[] = $this->dateError('shipping');
    /// }
    /// if ($errors !== []) {
    ///     return $this->validationError($errors);
    /// }
    /// $order->setDueDate($shipping);
    /// ```
    ///
    /// Collecting the reasons a request is invalid and bailing out on the list is how application
    /// code validates -- it is the thing a framework's constraint objects exist to replace, which is
    /// why the corpora barely write it and one method of the reference project writes three of them.
    /// Read as three unrelated guards, the last line reports a null that cannot arrive: the `if`
    /// about `$shipping` is behind the cursor and a branch that may not have run proves nothing to
    /// its siblings, and the guard that does leave is about `$errors`.
    ///
    /// The step between them is exact rather than a heuristic. An append always leaves the collector
    /// holding something, so a collector that is *empty* here is one no append ran on, so every
    /// condition that would have appended is false -- and `!($shipping === NULL)` is then an ordinary
    /// claim, put to [`proved_about`] exactly as the negated-guard arm above puts its own.
    ///
    /// What makes it sound is what it refuses.
    ///
    /// Every mention of the collector before the guard has to *be* one of the appends. `array_pop`,
    /// `array_filter`, an `unset`, a by-reference argument, a `use (&$errors)` capture, even a plain
    /// read: each means the emptiness may have another cause, and counting mentions against appends
    /// is how they are told apart with no dataflow model to ask.
    ///
    /// The append has to be a direct statement of the arm for the arm's condition to be the claim.
    /// Nested one level in, what an empty collector rules out is the *pair* of conditions and this
    /// would be claiming the outer one -- so such an append is read as accounted for and proves
    /// nothing, which loses a claim and invalidates none. An `elseif` chain falls out of the same
    /// rule rather than needing its own: the first arm's condition is claimed because reaching an
    /// empty collector means that arm did not run, and a later arm's is not, because ruling it out
    /// would need every arm above it ruled out first.
    ///
    /// A write to the subject *between* the check and the guard drops that check's claim. What an
    /// empty collector rules out is the value the check looked at, and anything written since is a
    /// different value -- the staleness [`Scope::narrowing_at`] measures after a guard, measured
    /// before this one.
    ///
    /// An assignment of the whole collector voids every claim above it and none below it: what it
    /// was given may be non-empty, and if it was then the guard leaves and none of this code runs.
    ///
    /// The statements read are the body's own, so the guard and the appends have to be siblings
    /// there -- a guard nested in a branch declines, which is the miss this deliberately keeps
    /// rather than reasoning about which list a `StmtId` sits in.
    fn proved_by_an_empty_collector(
        &self,
        hir: &FileHir,
        statement: StmtId,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
    ) -> Option<Proved> {
        let StmtData::If {
            condition,
            then_branch,
            ..
        } = hir.stmt(statement)
        else {
            return None;
        };
        let collector = a_non_empty_test(hir, *condition)?;
        if !always_leaves(hir, *then_branch, never) {
            return None;
        }

        let statements = hir.stmt_list(hir.body(self.body()).statements);
        let guard = statements.iter().position(|held| *held == statement)?;
        let flags = Flags {
            scope: self,
            at: hir.stmt(statement).range().start(),
            budget: FLAG_DEPTH,
            asserts,
        };

        let mut proved: Option<Proved> = None;
        for &earlier in &statements[..guard] {
            match collecting(hir, earlier, collector) {
                Collecting::Elsewhere | Collecting::Elsewhen => {}
                Collecting::Replaced => proved = None,
                Collecting::Unaccounted => return None,
                Collecting::Under(condition) => {
                    // A write to the subject between the check and the guard makes the complement
                    // stale: what an empty collector rules out is what the *check* saw, and the
                    // value here is whatever was written since. The same staleness `narrowing_at`
                    // measures on the other side of the guard, measured on this side of it.
                    if self.assigned_between(
                        hir,
                        subject,
                        hir.stmt(earlier).range().end(),
                        flags.at,
                        never,
                    ) {
                        continue;
                    }
                    let Some(more) = proved_about(hir, condition, subject, false, flags) else {
                        continue;
                    };
                    // Composed rather than ranked, for the reason `and_also` gives: two appends can
                    // be guarded by two conditions that each say something about one value.
                    proved = Some(match proved {
                        Some(held) => held.and_also(more, flags.at),
                        None => more,
                    });
                }
            }
        }

        proved
    }

    /// What the rest of an `if` chain proves, when the `elseif` branches leave as well.
    ///
    /// An `elseif` is an `if` inside the else, so this is the same reader applied one level in. Only
    /// a lone `if` there is a chain: an `else` with statements beside it is an ordinary else, and the
    /// branch above already answered for it.
    fn chained_guard(
        &self,
        hir: &FileHir,
        else_branch: lspkit_arena::IdSlice<StmtId>,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
    ) -> Option<Proved> {
        let [only] = hir.stmt_list(else_branch) else {
            return None;
        };
        if !matches!(hir.stmt(*only), StmtData::If { .. }) {
            return None;
        }
        self.proved_by(hir, *only, subject, never, asserts, PROVED_DEPTH)
            .map(|(_, _, proved)| proved)
    }
}

/// The class a guard proves for the expression `subject` names, at `offset`.
///
/// The counterpart of the narrowing that [`local_value`](crate::local_value) already folds in for a
/// plain local, for every other expression a guard can be written about. It exists because a guard
/// is sometimes the only claim in the file: `protected array $users = []` says nothing about what
/// is in it, and
///
/// ```php
/// if ($this->users[$uid] instanceof User) {
///     return $this->users[$uid]->hasPermission($permission);
/// }
/// ```
///
/// is how a keyed cache of entities is always written. Nothing else there says `User`.
///
/// Deliberately *not* used for a bare local: [`local_value`](crate::local_value) already ranks a
/// narrowing against the assignments around it, and a guard that always won would undo a later
/// assignment.
pub fn narrowed_at(
    hir: &FileHir,
    offset: TextSize,
    subject: &ValuePath,
    never: NeverReturns<'_>,
    asserts: AssertsArguments<'_>,
) -> Option<ValuePath> {
    narrowed_with_position(hir, offset, subject, never, asserts).map(|(_, path)| path)
}

/// The same, keeping where the guard was written.
///
/// For [`crate::slot_value`], which has a second claim about the same value to rank against it and
/// cannot tell which is the later one without this.
pub(crate) fn narrowed_with_position(
    hir: &FileHir,
    offset: TextSize,
    subject: &ValuePath,
    never: NeverReturns<'_>,
    asserts: AssertsArguments<'_>,
) -> Option<(TextSize, ValuePath)> {
    // A path rooted at a local is about the local of the scope that binds it, so the walk outward
    // stops where the name stops reaching: at a closure parameter or a closure that does not
    // capture it. `if ($models->isEmpty()) throw ...;` above `->each(function ($models) { ...
    // $models->first() ... })` is about a different `$models`, and reading it there proved the
    // inner group's first element present.
    let root = match &subject.root {
        PathRoot::Local(name) => Some(name.as_str()),
        _ => None,
    };
    for scope in Scope::chain_at(hir, offset).iter().rev() {
        if let Some(found) =
            scope.narrowing_at(hir, offset, Subject::Expression(subject), never, asserts)
        {
            return Some(found);
        }
        if let Some(name) = root
            && (scope.declares_parameter(hir, name) || !scope.reaches_outward(hir, name))
        {
            return None;
        }
    }
    None
}

/// The class a guard proves `$this` is, at `offset`.
///
/// Its own entry rather than a `ValuePath` the caller builds, because `$this` is the one receiver
/// whose path nobody writes down: it is not a local, so [`local_value`](crate::local_value) never
/// sees it, and until this existed it was always the class the method was declared in.
///
/// Which is wrong in the shape PHP uses instead of pattern matching. A base class asking what it
/// itself is --
///
/// ```php
/// if ($this instanceof RefurbishedKitApplication) {
///     $exclude = $this->getRefundInfo()['amount'] ?? 0;
/// }
/// ```
///
/// -- is a method that exists on the subclass and not on the class the code is written in, so
/// without the guard the call reads as undefined and the diagnostic says so.
pub fn narrowed_this(
    hir: &FileHir,
    offset: TextSize,
    never: NeverReturns<'_>,
    asserts: AssertsArguments<'_>,
) -> Option<ValuePath> {
    narrowed_at(hir, offset, &ValuePath::of(PathRoot::This), never, asserts)
}
