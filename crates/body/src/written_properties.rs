//! Which properties a stretch of code writes, whatever the writing is spelled with.

use phrost_hir::{
    ExprId, FileHir,
    body::{ExprData, StmtData, UnmodelledKind},
};
use phrost_model::TextRange;

use crate::{
    clone_with::clone_with,
    scope::Scope,
    walk::{visit_every_statement, visit_statements},
};

/// Every property in `within` that is assigned, counted up or down, unset, taken apart into or
/// walked into or given to a copy by `clone()`, as a range that ends where its name does. An element of one is a write of it, which is how PHP
/// judges who may.
///
/// What a call writes through a reference is not in it: that is for whoever knows the parameters.
pub fn properties_written_in(hir: &FileHir, within: TextRange) -> Vec<TextRange> {
    let mut written = Vec::new();
    for scope in Scope::every_scope(hir) {
        let statements = hir.body(scope.body()).statements;
        visit_statements(hir, statements, &mut |hir, expr| match hir.expr(expr) {
            ExprData::Assign { target, .. } | ExprData::CompoundAssign { target, .. } => {
                properties_of_target(hir, *target, &mut written);
            }
            _ => {
                let copy = clone_with(hir, expr);
                written.extend(
                    copy.iter()
                        .flat_map(|copy| &copy.entries)
                        .map(|one| one.name_range),
                );
            }
        });
        visit_every_statement(hir, statements, &mut |hir, id| match hir.stmt(id) {
            StmtData::Foreach { key, value, .. } => {
                for target in key.iter().chain([value]) {
                    properties_of_target(hir, *target, &mut written);
                }
            }
            StmtData::Unmodelled {
                inner,
                kind: UnmodelledKind::Unset,
                ..
            } => {
                for &target in hir.expr_list(*inner) {
                    properties_of_target(hir, target, &mut written);
                }
            }
            _ => {}
        });
    }
    written.retain(|at| within.contains_range(*at));
    written
}

fn properties_of_target(hir: &FileHir, target: ExprId, written: &mut Vec<TextRange>) {
    match hir.expr(target) {
        ExprData::PropertyAccess { range, .. } | ExprData::StaticPropertyAccess { range, .. } => {
            written.push(*range);
        }
        ExprData::Index { base, .. } => properties_of_target(hir, *base, written),
        ExprData::ArrayElement { value, .. } | ExprData::Reference { value, .. } => {
            properties_of_target(hir, *value, written);
        }
        ExprData::ArrayLiteral { elements, .. } => {
            for &element in hir.expr_list(*elements) {
                properties_of_target(hir, element, written);
            }
        }
        _ => {}
    }
}
