//! The parameters a partial application leaves open.
//!
//! PHP 8.6's `formatPair('id:', ?)` is a `Closure` taking what the placeholders left open and
//! handing back what the callee returns. The return is the first-class callable's and needs nothing
//! here; the parameters are the callee's with the bound ones taken out, which is what a call made
//! on the closure is checked against -- `$withPrefix('bad')` passes a string where the one open
//! parameter takes an `int`.

use phrost_body::{PathRoot, PathStep, ValuePath};
use phrost_hir::{
    FileHir,
    body::{ExprData, PartialSlot},
};

use crate::parameters::Parameter;

/// The callee's `parameters` that the callable `of` still takes, in the callee's order.
///
/// `of` is the never-made call a callable stands for; the slots are on the expression that wrote
/// it, which the call's source points at. A first-class callable binds nothing and hands the list
/// back untouched.
///
/// What each parameter becomes, by the RFC: a value binds it, `?` and `name: ?` leave it open, and
/// `...` leaves open every parameter nothing else mentioned. Without `...` a parameter nothing
/// mentions takes its default and is gone from the closure -- which is how `formatPair('id:', ?)`
/// takes one argument and not two. A variadic parameter collects the positional values past it; each
/// hole among them is one required parameter of its type, and the variadic itself stays open only
/// through `...`.
pub(crate) fn still_open(
    hir: &FileHir,
    of: &ValuePath,
    parameters: Box<[Parameter]>,
) -> Box<[Parameter]> {
    let Some(slots) = slots_of(hir, of) else {
        return parameters;
    };
    let mut open = vec![None::<bool>; parameters.len()];
    let variadic = parameters.iter().position(Parameter::is_variadic);
    // Each `?` in the variadic's place is one argument, so `tag('n', ?, ?)` on `int ...$sizes`
    // takes exactly two `int`s, not any number of them.
    let mut variadic_holes = 0;
    let mut position = 0;
    let mut rest = false;
    for slot in slots {
        match slot {
            PartialSlot::Rest => rest = true,
            PartialSlot::Bound | PartialSlot::Hole => {
                let hole = matches!(slot, PartialSlot::Hole);
                match variadic {
                    Some(variadic) if position >= variadic => variadic_holes += usize::from(hole),
                    _ => {
                        if let Some(state) = open.get_mut(position) {
                            *state = Some(hole);
                        }
                    }
                }
                position += 1;
            }
            PartialSlot::NamedBound(name) | PartialSlot::NamedHole(name) => {
                let hole = matches!(slot, PartialSlot::NamedHole(_));
                if let Some(state) = parameters
                    .iter()
                    .position(|parameter| parameter.name() == name)
                    .and_then(|at| open.get_mut(at))
                {
                    *state = Some(hole);
                }
            }
        }
    }
    let mut kept = Vec::with_capacity(parameters.len() + variadic_holes);
    for (parameter, state) in parameters.into_iter().zip(open) {
        if parameter.is_variadic() {
            for _ in 0..variadic_holes {
                kept.push(parameter.one_of_many());
            }
            // `f(1, 2, ...)` on `int ...$xs` binds two and still collects the rest.
            if rest || state == Some(true) {
                kept.push(parameter);
            }
            continue;
        }
        if state.unwrap_or(rest) {
            kept.push(parameter);
        }
    }
    kept.into_boxed_slice()
}

/// The slots written by the expression a callable's never-made call came from, and `None` for a
/// first-class callable, which binds nothing.
fn slots_of<'h>(hir: &'h FileHir, of: &ValuePath) -> Option<&'h [PartialSlot]> {
    let call = match (of.steps.last(), &of.root) {
        (Some(PathStep::MethodReturn { call, .. }), _) => call,
        (None, PathRoot::FunctionReturn { call, .. }) => call,
        _ => return None,
    };
    match hir.expr(call.expr()?) {
        ExprData::CallableFunction { partial, .. } | ExprData::CallableMember { partial, .. } => {
            partial.as_deref().map(|partial| &*partial.slots)
        }
        _ => None,
    }
}
