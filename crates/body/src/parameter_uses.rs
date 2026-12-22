//! What a body does with one of its parameters, and what a call loses with one of its arguments.

use phrost_hir::{ExprId, FileHir, body::ExprData};
use phrost_model::TextRange;

use crate::{
    occurrences::{hides_variables, in_scope, local_occurrences},
    scope::Scope,
    walk::visit_expression,
};

/// Every place the parameter written at `declared` is used below its own declaration. None in a
/// declaration without a body.
///
/// `None` where the body reaches variables by names this cannot see -- `$$name`, `extract()`, an
/// `include`: there is then no saying the parameter is unused.
pub fn parameter_uses(hir: &FileHir, declared: TextRange, name: &str) -> Option<Vec<TextRange>> {
    let owner = Scope::every_scope(hir).into_iter().find(|scope| {
        hir.param_list(scope.params())
            .iter()
            .any(|&id| hir.param(id).name_range == declared)
    });
    let Some(owner) = owner else {
        return Some(Vec::new());
    };
    (!hides_variables(hir, &owner)).then(|| {
        local_occurrences(hir, declared.start(), name)
            .into_iter()
            .map(|occurrence| occurrence.range)
            .filter(|range| *range != declared)
            .collect()
    })
}

/// Every place the body of the method or function named at `declared` writes the variable `name`.
/// What a new parameter of that name would run into.
pub fn variable_uses(hir: &FileHir, declared: TextRange, name: &str) -> Vec<TextRange> {
    let methods = hir
        .classes()
        .flat_map(|(_, class)| hir.member_list(class.members))
        .map(|&id| hir.member(id))
        .map(|member| (member.name_range, member.body));
    let functions = hir
        .functions()
        .map(|(_, function)| (function.name_range, function.body));
    let Some(body) = methods
        .chain(functions)
        .find(|(name_range, _)| *name_range == declared)
        .and_then(|(_, body)| body)
    else {
        return Vec::new();
    };
    Scope::every_scope(hir)
        .iter()
        .filter(|scope| scope.body() == body)
        .flat_map(|scope| in_scope(hir, scope, name))
        .map(|occurrence| occurrence.range)
        .collect()
}

/// What evaluating an expression does besides producing its value.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum ArgumentEffect {
    Nothing,
    /// It calls something, which may do anything and in an argument is nearly always a getter.
    Calls,
    /// It writes a variable, leaves, or includes a file: the lines around it rely on that.
    Writes,
}

/// See [`ArgumentEffect`]. A closure's own body is not evaluated where the closure is written.
pub fn argument_effect(hir: &FileHir, expr: ExprId) -> ArgumentEffect {
    let mut found = ArgumentEffect::Nothing;
    visit_expression(hir, expr, &mut |hir, id| {
        let one = match hir.expr(id) {
            ExprData::Assign { .. }
            | ExprData::CompoundAssign { .. }
            | ExprData::Include { .. }
            | ExprData::Throw { .. }
            | ExprData::Terminate { .. } => ArgumentEffect::Writes,
            ExprData::New { .. }
            | ExprData::MethodCall { .. }
            | ExprData::StaticCall { .. }
            | ExprData::FunctionCall { .. }
            | ExprData::IndirectCall { .. } => ArgumentEffect::Calls,
            _ => ArgumentEffect::Nothing,
        };
        found = found.max(one);
    });
    found
}
