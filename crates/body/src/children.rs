//! What is directly inside one expression, in the order PHP evaluates it.
//!
//! Beside [`visit_expression`](crate::walk::visit_expression), which goes all the way down: a walk
//! that carries something backwards or forwards through a program -- what is still wanted, what has
//! been bound -- has to do its own descending, one level at a time.

use phrost_hir::{
    ExprId, FileHir,
    body::{ArrayElementKind, CallableReceiver, ClassTarget, ExprData},
};

/// The values a call is passed, without the `name:` or `...` around one.
pub(crate) fn arguments_of(hir: &FileHir, call: ExprId) -> Vec<ExprId> {
    let args = match hir.expr(call) {
        ExprData::MethodCall { args, .. }
        | ExprData::StaticCall { args, .. }
        | ExprData::FunctionCall { args, .. }
        | ExprData::IndirectCall { args, .. }
        | ExprData::New { args, .. } => *args,
        ExprData::CallableFunction {
            partial: Some(partial),
            ..
        }
        | ExprData::CallableMember {
            partial: Some(partial),
            ..
        } => partial.args,
        _ => return Vec::new(),
    };
    hir.expr_list(args)
        .iter()
        .map(|&argument| match hir.expr(argument) {
            ExprData::Argument { value, .. } => *value,
            _ => argument,
        })
        .collect()
}

/// The expressions directly inside one, in the order PHP evaluates them.
///
/// Exhaustive for the reason [`visit_expression`](crate::walk::visit_expression) is: a shape left
/// out makes the locals written inside it invisible, and a value nobody saw read is one nobody
/// hands over.
pub(crate) fn children(hir: &FileHir, expr: ExprId) -> Vec<ExprId> {
    fn class(target: &ClassTarget) -> Option<ExprId> {
        match target {
            ClassTarget::Expr(id) => Some(*id),
            ClassTarget::Named(_) | ClassTarget::Relative { .. } => None,
        }
    }
    let mut out = Vec::new();
    match hir.expr(expr) {
        ExprData::Assign { target, value, .. } => out.extend([*target, *value]),
        ExprData::CompoundAssign { target, value, .. } => {
            out.push(*target);
            out.extend(*value);
        }
        ExprData::New { class: target, .. } => out.extend(class(target)),
        ExprData::StaticCall {
            class: target,
            selector,
            ..
        }
        | ExprData::StaticPropertyAccess {
            class: target,
            selector,
            ..
        }
        | ExprData::ClassConstAccess {
            class: target,
            selector,
            ..
        } => {
            out.extend(class(target));
            out.extend(*selector);
        }
        ExprData::MethodCall {
            receiver, selector, ..
        }
        | ExprData::PropertyAccess {
            receiver, selector, ..
        } => {
            out.push(*receiver);
            out.extend(*selector);
        }
        ExprData::CallableMember {
            receiver, selector, ..
        } => {
            match receiver {
                CallableReceiver::Value(value) => out.push(*value),
                CallableReceiver::Class(target) => out.extend(class(target)),
            }
            out.extend(*selector);
        }
        ExprData::IndirectCall { callee, .. } => out.push(*callee),
        ExprData::Instanceof {
            value,
            class: target,
            ..
        } => {
            out.push(*value);
            out.extend(class(target));
        }
        ExprData::Index { base, index, .. } => {
            out.push(*base);
            out.extend(*index);
        }
        ExprData::ArrayElement { kind, value, .. } => {
            if let ArrayElementKind::ComputedKey { key } = kind {
                out.push(*key);
            }
            out.push(*value);
        }
        ExprData::Cloned { value, .. }
        | ExprData::Reference { value, .. }
        | ExprData::Cast { value, .. }
        | ExprData::Argument { value, .. }
        | ExprData::Not { value, .. }
        | ExprData::Signed { value, .. }
        | ExprData::Throw { value, .. }
        | ExprData::NullTest { value, .. }
        | ExprData::BoolTest { value, .. }
        | ExprData::Include { path: value, .. } => out.push(*value),
        ExprData::Logical { left, right, .. }
        | ExprData::Coalesce { left, right, .. }
        | ExprData::Comparison { left, right, .. }
        | ExprData::Arithmetic { left, right, .. } => out.extend([*left, *right]),
        ExprData::Conditional {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            out.push(*condition);
            out.extend(*then_branch);
            out.push(*else_branch);
        }
        ExprData::Match { subject, arms, .. } => {
            out.push(*subject);
            for &arm in hir.match_arm_list(*arms) {
                let arm = hir.match_arm(arm);
                out.extend_from_slice(hir.expr_list(arm.conditions));
                out.push(arm.body);
            }
        }
        ExprData::Closure { captures, .. } => out.extend_from_slice(hir.expr_list(*captures)),
        ExprData::ArrayLiteral {
            elements: inner, ..
        }
        | ExprData::Operator { inner, .. }
        | ExprData::Terminate { inner, .. }
        | ExprData::Unmodelled { inner, .. } => out.extend_from_slice(hir.expr_list(*inner)),
        ExprData::FunctionCall { .. }
        | ExprData::CallableFunction { .. }
        | ExprData::Variable { .. }
        | ExprData::IndirectVariable { .. }
        | ExprData::ConstantAccess { .. }
        | ExprData::Literal { .. } => {}
    }
    out.extend(arguments_of(hir, expr));
    out
}
