//! A closure an arrow function could say instead.
//!
//! The two differ in one place: an arrow function captures every outer variable its expression
//! mentions, and only those, while a closure sees what `use` names and nothing else. So the body is
//! convertible only where the two sets are the same one. The rest of what is refused is what the
//! arrow form cannot write at all.

use phrost_hir::{
    ExprId, FileHir, TypeRefData,
    body::{ClosureKind, ExprData, StmtData},
};
use phrost_model::{BuiltinTy, Name, TextRange};

use crate::{scope::Scope, walk::visit_expression};

/// A closure that can be rewritten, as the places the rewrite reads.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ArrowConvertible {
    pub closure: TextRange,
    /// The braces included.
    pub body: TextRange,
    /// The one `return` statement the body is.
    pub statement: TextRange,
}

/// Names PHP makes visible in every scope, so reading one captures nothing.
const SUPERGLOBALS: [&str; 10] = [
    "this", "GLOBALS", "_SERVER", "_GET", "_POST", "_FILES", "_COOKIE", "_SESSION", "_REQUEST",
    "_ENV",
];

/// The closure whose header holds `at`, when an arrow function means the same.
pub fn arrow_convertible_at(hir: &FileHir, at: TextRange) -> Option<ArrowConvertible> {
    let mut found = None;
    Scope::visit_every_expression(hir, &mut |hir, expr| {
        let ExprData::Closure {
            kind: ClosureKind::Closure | ClosureKind::StaticClosure,
            body,
            range,
            ..
        } = hir.expr(expr)
        else {
            return;
        };
        let header = TextRange::new(range.start(), hir.body(*body).range.start());
        if header.contains_range(at) {
            found = Some(expr);
        }
    });
    convertible(hir, found?)
}

fn convertible(hir: &FileHir, closure: ExprId) -> Option<ArrowConvertible> {
    let ExprData::Closure {
        params,
        captures,
        return_type,
        body,
        range,
        ..
    } = hir.expr(closure)
    else {
        return None;
    };
    if let Some(ty) = return_type
        && matches!(
            hir.type_ref(*ty),
            TypeRefData::Builtin(BuiltinTy::Void | BuiltinTy::Never)
        )
    {
        return None;
    }
    let body = hir.body(*body);
    let &[only] = hir.stmt_list(body.statements) else {
        return None;
    };
    let StmtData::Return {
        value: Some(value),
        range: statement,
    } = hir.stmt(only)
    else {
        return None;
    };

    // A by-reference capture is wrapped in a `Reference`, so it is not a variable here.
    let mut captured = Vec::new();
    for &capture in hir.expr_list(*captures) {
        let ExprData::Variable { name, .. } = hir.expr(capture) else {
            return None;
        };
        captured.push(name.clone());
    }
    let mut read = Vec::new();
    if !reads(hir, *value, &mut read) {
        return None;
    }
    let bound = |name: &Name| {
        SUPERGLOBALS.contains(&name.as_str())
            || captured.contains(name)
            || hir
                .param_list(*params)
                .iter()
                .any(|&param| hir.param(param).name == *name)
    };
    // Both directions: a name read and never captured would start being captured, and a capture
    // never mentioned would stop being one, which `compact` and `include` can tell.
    (read.iter().all(bound) && captured.iter().all(|name| read.contains(name))).then_some(
        ArrowConvertible {
            closure: *range,
            body: body.range,
            statement: *statement,
        },
    )
}

/// Collects the outer variables `expr` mentions, and answers `false` where it holds something that
/// writes a variable or reads the scope by a way no name shows.
fn reads(hir: &FileHir, expr: ExprId, out: &mut Vec<Name>) -> bool {
    let mut plain = true;
    visit_expression(hir, expr, &mut |hir, expr| match hir.expr(expr) {
        ExprData::Variable { name, .. } => out.push(name.clone()),
        ExprData::Assign { .. }
        | ExprData::CompoundAssign { .. }
        | ExprData::IndirectVariable { .. }
        | ExprData::Include { .. } => plain = false,
        // A nested arrow function captures through this one, so what its body mentions is mentioned
        // here; the walk stops at its edge.
        ExprData::Closure {
            kind, params, body, ..
        } if kind.is_arrow() => {
            for &statement in hir.stmt_list(hir.body(*body).statements) {
                let StmtData::Return {
                    value: Some(value), ..
                } = hir.stmt(statement)
                else {
                    continue;
                };
                let mut inner = Vec::new();
                plain &= reads(hir, *value, &mut inner);
                inner.retain(|name| {
                    !hir.param_list(*params)
                        .iter()
                        .any(|&param| hir.param(param).name == *name)
                });
                out.append(&mut inner);
            }
        }
        _ => {}
    });
    plain
}
