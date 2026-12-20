//! What a `switch` proves for the code after it: that every `case` whose arms leave the function
//! did not match.

use super::*;
use crate::walk::leaves;

impl Scope {
    /// `switch ($key) { case 'foo': case 'bar': return 0; }` proves, past the statement, that
    /// `$key` is neither: matching either runs arms that end in `return`, and PHP tests the cases
    /// by `==` in order, so a value reaching the next line matched none of those.
    ///
    /// A case is counted by the arms matching it runs -- its own and those it falls into, up to the
    /// first that leaves -- and only where that one leaves the *function*. A `break` ends the switch
    /// and reaches the next line, so a case ending in one proves nothing about its value; nor does
    /// one whose arms fall off the end. A `default` changes none of this, since it is taken only
    /// after every case was tested. `switch (true)` writes conditions rather than values, and is
    /// left to the arms.
    pub(super) fn proved_past_a_switch(
        &self,
        hir: &FileHir,
        statement: StmtId,
        subject: Subject<'_>,
        never: NeverReturns<'_>,
    ) -> Option<Proved> {
        let StmtData::Switch {
            subject: compared,
            cases,
            ..
        } = hir.stmt(statement)
        else {
            return None;
        };
        if matches!(
            hir.expr(*compared),
            ExprData::Literal {
                kind: LiteralKind::True | LiteralKind::False,
                ..
            }
        ) {
            return None;
        }
        let range = hir.stmt(statement).range();
        if self.may_be_assigned_between(
            hir,
            subject,
            hir.expr(*compared).range().end(),
            range.end() + TextSize::from(1),
            never,
        ) {
            return None;
        }
        let cases = hir.switch_case_list(*cases);
        let mut proved: Option<Proved> = None;
        for (index, &case) in cases.iter().enumerate() {
            let data = hir.switch_case(case);
            if data.is_default {
                continue;
            }
            let ends = cases[index..]
                .iter()
                .find(|&&arm| leaves(hir, hir.switch_case(arm).body, true, never));
            let leaves_the_function =
                ends.is_some_and(|&arm| leaves(hir, hir.switch_case(arm).body, false, never));
            if !leaves_the_function {
                continue;
            }
            for &value in hir.expr_list(data.conditions) {
                let Some(failed) =
                    proved_by_comparison(hir, CompareOp::Equal, *compared, value, subject, false)
                else {
                    continue;
                };
                // Composed rather than ranked, as a chain of leaving `elseif`s is: each claim is
                // read about the value the one before it left.
                proved = Some(match proved {
                    Some(before) => failed.about(ValuePath::of(before.root(range.start()))),
                    None => failed,
                });
            }
        }
        proved
    }
}
