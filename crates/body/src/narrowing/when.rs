//! A claim a leaving guard made on a condition, read where the condition is known to hold.
//!
//! `if ($signedIn && $account === null) { return; }` says nothing about `$account` on its own --
//! past it, either `$signedIn` was false or the account is there -- and everything below it that
//! tests `$signedIn` again is on the second path: `if ($signedIn && $account->id === $me)` and
//! `if ($signedIn) { return $account->id; }` cannot meet a null. PHPStan reads both (its
//! conditional expressions); without it they were findings in a real application's login flow.
//!
//! Kept narrow on purpose. The condition is a local tested for its truth, `$flag` or `!$flag`, one
//! operand of the leaving guard's `&&`, and tested again by an enclosing branch or a left operand of
//! `&&` around the position -- with no write to it in between, which would make the second test
//! about a different value. What the other operand proves is read the way any leaving guard's
//! complement is, by `proved_about`, and ranked against the other claims by where the guard ends.

use phrost_hir::{
    ExprId, FileHir,
    body::{ExprData, LogicalOp, StmtData},
};
use phrost_model::TextSize;

use super::{FLAG_DEPTH, Flags, Proved, Subject, proved_about};
use crate::{
    scope::Scope,
    walk::{AssertsArguments, NeverReturns, always_leaves, visit_preceding_statements},
};

/// A local known to test `truthy` from `from` on, where an enclosing condition tested it.
struct Tested<'h> {
    name: &'h str,
    truthy: bool,
    from: TextSize,
}

impl Scope {
    /// What a leaving guard conditioned on a flag proves about `subject`, where an enclosing test
    /// of the same flag holds at `offset`: the guard's start, its end, and the claim.
    pub(super) fn proved_when(
        &self,
        hir: &FileHir,
        offset: TextSize,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
        asserts: AssertsArguments<'_>,
    ) -> Option<(TextSize, TextSize, Proved)> {
        let facts = crate::facts::BodyFacts::of(hir);
        // Before anything else: a guard of the shape stands before the position. The facts keep
        // the body's guards of that shape, and most bodies have none.
        let guards = facts.flag_guards(self.body());
        if !guards.iter().any(|guard| guard.over.end() <= offset) {
            return None;
        }
        let mut tested = Vec::new();
        for guard in facts
            .if_guards_at(self.body(), offset)
            .chain(facts.operand_guards_at(self.body(), offset))
        {
            if guard.against.is_none() {
                let from = hir.expr(guard.condition).range().start();
                Self::collect_tested(hir, guard.condition, guard.positive, from, &mut tested);
            }
        }
        // And before the walk, one of them is on a flag tested around the position.
        let candidate = |guard: &crate::facts::Guard| {
            guard.over.end() <= offset
                && Self::flag_operand(hir, guard.condition).is_some_and(|(name, truthy, _)| {
                    tested
                        .iter()
                        .any(|test| test.name == name && test.truthy == truthy)
                })
        };
        if !guards.iter().any(candidate) {
            return None;
        }

        let mut found = None;
        visit_preceding_statements(
            hir,
            hir.body(self.body()).statements,
            offset,
            never,
            &mut |hir, statement| {
                let StmtData::If {
                    condition,
                    then_branch,
                    ..
                } = hir.stmt(statement)
                else {
                    return;
                };
                let range = hir.stmt(statement).range();
                let Some((name, truthy, rest)) = Self::flag_operand(hir, *condition) else {
                    return;
                };
                let Some(test) = tested.iter().find(|test| {
                    test.name == name && test.truthy == truthy && test.from >= range.end()
                }) else {
                    return;
                };
                if self.flag_written_between(hir, name, range.start(), test.from) {
                    return;
                }
                let flags = Flags {
                    scope: self,
                    at: hir.expr(*condition).range().start(),
                    budget: FLAG_DEPTH,
                    asserts,
                };
                // The condition first and whether the branch leaves after, as `proved_by` orders
                // them: the second may resolve a call, and most guards say nothing about the value.
                if let Some(proved) = proved_about(hir, rest, subject, false, flags)
                    && always_leaves(hir, *then_branch, never)
                {
                    found = Some((range.start(), range.end(), proved));
                }
            },
        );
        found
    }

    /// The flags `condition` holding at `positive` says the truth of: a bare local, through `!`,
    /// each operand of an `&&` that held, and of an `||` that failed.
    fn collect_tested<'h>(
        hir: &'h FileHir,
        condition: ExprId,
        positive: bool,
        from: TextSize,
        out: &mut Vec<Tested<'h>>,
    ) {
        match hir.expr(condition) {
            ExprData::Variable { name, .. } => out.push(Tested {
                name: name.as_str(),
                truthy: positive,
                from,
            }),
            ExprData::Not { value, .. } => Self::collect_tested(hir, *value, !positive, from, out),
            ExprData::Logical {
                operator,
                left,
                right,
                ..
            } if matches!(
                (operator, positive),
                (LogicalOp::And, true) | (LogicalOp::Or, false)
            ) =>
            {
                Self::collect_tested(hir, *left, positive, from, out);
                Self::collect_tested(hir, *right, positive, from, out);
            }
            _ => {}
        }
    }

    /// `$flag && rest` or `rest && $flag`, with `!$flag` for a flag tested false: the flag's name,
    /// the truth the guard tested it for, and the other operand.
    pub(crate) fn flag_operand(hir: &FileHir, condition: ExprId) -> Option<(&str, bool, ExprId)> {
        let ExprData::Logical {
            operator: LogicalOp::And,
            left,
            right,
            ..
        } = hir.expr(condition)
        else {
            return None;
        };
        let flag = |expr: ExprId| match hir.expr(expr) {
            ExprData::Variable { name, .. } => Some((name.as_str(), true)),
            ExprData::Not { value, .. } => match hir.expr(*value) {
                ExprData::Variable { name, .. } => Some((name.as_str(), false)),
                _ => None,
            },
            _ => None,
        };
        match (flag(*left), flag(*right)) {
            (Some((name, truthy)), _) => Some((name, truthy, *right)),
            (None, Some((name, truthy))) => Some((name, truthy, *left)),
            (None, None) => None,
        }
    }

    /// Whether anything writes `name` between two positions -- an assignment, a `foreach` target,
    /// a reference -- which would make a later test of it about another value.
    fn flag_written_between(
        &self,
        hir: &FileHir,
        name: &str,
        from: TextSize,
        to: TextSize,
    ) -> bool {
        crate::facts::BodyFacts::of(hir)
            .writes_rooted_at(self.body(), name)
            .any(|site| site.range.start() >= from && site.range.start() < to)
    }
}
