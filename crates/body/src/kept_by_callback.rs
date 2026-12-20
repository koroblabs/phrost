//! What a callback written at a filter keeps of the value it is handed.
//!
//! `array_filter($rows, fn ($row) => $row !== null)` keeps the rows the closure says yes to, and
//! the closure says yes exactly where its condition holds -- so what the condition proves about
//! the parameter when it is true is what every kept element is. The same reading `if ($row !==
//! null)` gets, through the same reader of a condition, so a filter and a guard cannot disagree
//! about what `instanceof`, `!== null` or `is_int()` proves.

use phrost_hir::{ExprId, FileHir, body::ExprData, body::StmtData};
use phrost_model::TextSize;

use crate::{
    narrowing::Subject,
    path::{PathRoot, ValuePath},
    scope::Scope,
    walk::AssertsArguments,
};

/// The first parameter of `callback`, as its condition proves it on the way to `true`, and where
/// the condition is written -- the position to resolve the path at, inside the closure.
///
/// Only a closure whose body is one `return` of a condition, which is every arrow function and the
/// usual long-hand filter. Anything else -- several statements, a parameter the condition says
/// nothing about -- keeps nothing this can name, and `None` leaves the declaration standing.
pub fn kept_by_callback(
    hir: &FileHir,
    callback: ExprId,
    asserts: AssertsArguments<'_>,
) -> Option<(TextSize, ValuePath)> {
    let ExprData::Closure { params, body, .. } = hir.expr(callback) else {
        return None;
    };
    let parameter = hir.param(*hir.param_list(*params).first()?).name.clone();
    let [statement] = hir.stmt_list(hir.body(*body).statements) else {
        return None;
    };
    let StmtData::Return {
        value: Some(condition),
        ..
    } = hir.stmt(*statement)
    else {
        return None;
    };
    let at = hir.expr(*condition).range().start();
    let scope = Scope::chain_at(hir, at).pop()?;
    let subject = ValuePath::of(PathRoot::Local(parameter));
    let proved = scope.proved_by_condition(
        hir,
        *condition,
        Subject::Expression(&subject),
        true,
        asserts,
    )?;
    Some((at, ValuePath::of(proved.root(at))))
}
