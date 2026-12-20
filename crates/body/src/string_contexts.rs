//! Every expression PHP converts to a string where it stands.
//!
//! One list for every reader of the rule, which is the point of it: an object with no `__toString`
//! is an `Error` and an array is a warning that prints `Array`, and both are raised by the same
//! places -- checked against PHP 8.6.1, all of them: an operand of `.`, a hole in an interpolated
//! string or a heredoc, the right side of `.=` and the value it is appended to, a `(string)` cast,
//! and every argument of `echo` and `<?=`. The object rule once read the first two alone, so the
//! same object echoed was silent where the same object concatenated was an error.
//!
//! What is not here, because the conversion is somebody else's: a parameter typed `string` takes
//! its argument through the argument checks, `sprintf('%s')` and `strval()` among them, and a
//! computed property name `$x->{$name}` is read where the access is.

use phrost_hir::{
    ExprId, FileHir,
    body::{ExprData, Passage, StmtData, UnmodelledKind},
};
use phrost_model::BuiltinTy;

use crate::scope::Scope;

/// Every expression converted to a string, in source order.
pub fn converted_to_string(hir: &FileHir) -> Vec<ExprId> {
    let mut found = Vec::new();
    crate::occurrences::visit_every_expression(hir, &mut |hir, expr| match hir.expr(expr) {
        // `.` and an interpolated string: the only two shapes that lower to an operator producing a
        // string.
        ExprData::Operator {
            produces, inner, ..
        } if produces.is_string() => found.extend_from_slice(hir.expr_list(*inner)),
        // `.=`, whose result lowering refines by what is appended -- `non-falsy-string` for a
        // literal -- so any string at all, and both sides: PHP converts what the target held too.
        ExprData::CompoundAssign {
            target,
            value: Some(value),
            produces: Some(produced),
            ..
        } if produced.is_string() => found.extend([*target, *value]),
        ExprData::Cast {
            to: BuiltinTy::String,
            value,
            ..
        } => found.push(*value),
        _ => {}
    });
    for scope in Scope::every_scope(hir) {
        crate::walk::visit_every_statement(
            hir,
            hir.body(scope.body()).statements,
            &mut |hir, id| {
                // `echo`, `<?=` and `declare` are the statements that walk straight through without
                // being modelled; a `declare` holds a literal, which converts to nothing interesting.
                if let StmtData::Unmodelled {
                    inner,
                    passage: Passage::Onward,
                    kind: UnmodelledKind::Statement,
                    ..
                } = hir.stmt(id)
                {
                    found.extend_from_slice(hir.expr_list(*inner));
                }
            },
        );
    }
    found.sort_by_key(|&expr| hir.expr(expr).range().start());
    found.dedup();
    found
}
