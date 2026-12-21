//! A `switch` whose every arm does one thing, which is what a `match` writes.
//!
//! Only the shape is read here. Whether `==` and `===` pick the same arm takes types, which the
//! layer above has.

use phrost_hir::{
    ExprId, FileHir,
    body::{AssignOp, ExprData, LeaveKind, StmtData},
};
use phrost_model::{Name, TextRange};

use crate::{scope::Scope, walk::visit_every_statement};

/// A `switch` that has the shape of a `match`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SwitchConvertible {
    pub switch: TextRange,
    pub subject: ExprId,
    /// The variable every arm assigns, or `None` where every arm returns.
    pub assigns: Option<SwitchAssigns>,
    /// The labelled arms in source order.
    pub arms: Vec<SwitchArm>,
    pub default: SwitchArm,
}

/// The one variable the arms of a [`SwitchConvertible`] write.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SwitchAssigns {
    pub name: Name,
    pub target: TextRange,
}

/// One arm: its labels, and the statement that gives its value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SwitchArm {
    pub labels: Vec<ExprId>,
    /// The `return` or the assignment, with its `;`.
    pub statement: TextRange,
    /// The `break;` after an assignment.
    pub leave: Option<TextRange>,
}

/// The innermost `switch` around `at`, when it has the shape of a `match`.
pub fn switch_convertible_at(hir: &FileHir, at: TextRange) -> Option<SwitchConvertible> {
    let scope = Scope::chain_at(hir, at.start()).pop()?;
    let mut found: Option<phrost_hir::StmtId> = None;
    visit_every_statement(hir, hir.body(scope.body()).statements, &mut |hir, id| {
        if let StmtData::Switch { range, .. } = hir.stmt(id)
            && range.contains_range(at)
            && found.is_none_or(|held| range.len() < hir.stmt(held).range().len())
        {
            found = Some(id);
        }
    });
    let StmtData::Switch {
        subject,
        cases,
        range,
    } = hir.stmt(found?)
    else {
        return None;
    };

    let cases = hir.switch_case_list(*cases);
    let (&last, labelled) = cases.split_last()?;
    let mut assigns = None;
    let mut arms = Vec::new();
    for &case in labelled {
        let case = hir.switch_case(case);
        if case.is_default || case.conditions.is_empty() {
            return None;
        }
        arms.push(arm(hir, case, false, &mut assigns)?);
    }
    // Without a `default` a `match` throws where the `switch` did nothing, and one that shares its
    // arm with labels has no spelling in a `match`.
    let last = hir.switch_case(last);
    if !last.is_default || !hir.expr_list(last.conditions).is_empty() || arms.is_empty() {
        return None;
    }
    let default = arm(hir, last, true, &mut assigns)?;
    Some(SwitchConvertible {
        switch: *range,
        subject: *subject,
        assigns: assigns.flatten(),
        arms,
        default,
    })
}

/// One case read as an arm. `shape` is what the arms before it settled: unset for the first,
/// `Some(None)` for returning, `Some(Some(_))` for assigning that variable. `is_last` is the one arm
/// with nothing to fall into, whose `break;` many leave out.
fn arm(
    hir: &FileHir,
    case: &phrost_hir::body::SwitchCaseData,
    is_last: bool,
    shape: &mut Option<Option<SwitchAssigns>>,
) -> Option<SwitchArm> {
    let (first, second) = match *hir.stmt_list(case.body) {
        [only] => (only, None),
        [first, second] => (first, Some(second)),
        _ => return None,
    };
    let (statement, written, leave) = match hir.stmt(first) {
        StmtData::Return {
            value: Some(_),
            range,
        } if second.is_none() => (*range, None, None),
        StmtData::Expr { expr, range } if second.is_some() || is_last => {
            let leave = match second.map(|second| hir.stmt(second)) {
                None => None,
                Some(StmtData::Leave {
                    kind: LeaveKind::Break,
                    range,
                }) => Some(*range),
                Some(_) => return None,
            };
            let ExprData::Assign {
                operator: AssignOp::Plain,
                target,
                value,
                ..
            } = hir.expr(*expr)
            else {
                return None;
            };
            let ExprData::Variable {
                name,
                range: target,
            } = hir.expr(*target)
            else {
                return None;
            };
            if matches!(hir.expr(*value), ExprData::Reference { .. }) {
                return None;
            }
            let written = SwitchAssigns {
                name: name.clone(),
                target: *target,
            };
            (*range, Some(written), leave)
        }
        _ => return None,
    };
    match shape {
        None => *shape = Some(written),
        Some(held) => {
            if held.as_ref().map(|held| &held.name) != written.as_ref().map(|held| &held.name) {
                return None;
            }
        }
    }
    Some(SwitchArm {
        labels: hir.expr_list(case.conditions).to_vec(),
        statement,
        leave,
    })
}
