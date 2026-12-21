//! A value used in a way no value of its kind can be.
//!
//! `Value of type int is not callable` and `clone(): Argument #1 ($object) must be of type object`.
//! Both stop the line, so like the non-object receiver this is proof rather than an absence of
//! knowledge -- see [`impossible_uses`](phrost_view::IndexView::impossible_uses) for which kinds,
//! which was run rather than reasoned: a string and an array are both callables PHP accepts.

use phrost_view::{IndexView, UsedAs};

use super::{Check, Diagnostic, Severity};

pub(crate) const IMPOSSIBLE_USE: &str = "impossible-use";

pub(super) struct ImpossibleUse;

impl Check for ImpossibleUse {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.impossible_uses() {
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Error,
                code: IMPOSSIBLE_USE,
                message: match (found.used, &found.class) {
                    (UsedAs::Invoked, Some(class)) => {
                        format!("an object of {class} is not callable: it declares no __invoke")
                    }
                    (UsedAs::Subscripted, Some(class)) => {
                        format!("an object of {class} cannot be used as an array: it is not an ArrayAccess")
                    }
                    (UsedAs::AsAString, Some(class)) => format!(
                        "an object of {class} cannot be converted to a string: it declares no __toString"
                    ),
                    (UsedAs::InArithmetic, Some(class)) => format!(
                        "an object of {class} cannot be an operand of arithmetic: PHP throws `Unsupported operand types`"
                    ),
                    (UsedAs::InArithmetic, None) => format!(
                        "{} cannot be an operand of arithmetic here: PHP throws `Unsupported operand types`",
                        match found.kind {
                            phrost_model::BuiltinTy::Array => "an array",
                            _ => "this value",
                        }
                    ),
                    (UsedAs::ElementWritten, _) if found.kind == phrost_model::BuiltinTy::String => {
                        "a string takes a write only at a position: PHP throws `Cannot access offset of type string on string`".to_owned()
                    }
                    (UsedAs::AppendedTo, _) if found.kind == phrost_model::BuiltinTy::String => {
                        "a string cannot be appended to with `[]`: PHP throws `[] operator not supported for strings`".to_owned()
                    }
                    (UsedAs::ElementWritten | UsedAs::AppendedTo, _) => format!(
                        "a value of type {} cannot have an element written: PHP throws `Cannot use a scalar value as an array`",
                        found.kind.as_str()
                    ),
                    (UsedAs::Spread, Some(class)) => format!(
                        "an object of {class} cannot be unpacked: it is not a Traversable"
                    ),
                    (UsedAs::Spread, None) => format!(
                        "a value of type {} cannot be unpacked: PHP takes only an array or a Traversable",
                        found.kind.as_str()
                    ),
                    (UsedAs::Thrown, Some(class)) => {
                        format!("an object of {class} cannot be thrown: it is not a Throwable")
                    }
                    (UsedAs::Thrown, None) => format!(
                        "a value of type {} cannot be thrown: PHP throws only objects",
                        found.kind.as_str()
                    ),
                    (UsedAs::Subscripted | UsedAs::AsAString, None) => continue,
                    (UsedAs::Invoked, None) => {
                        format!("a value of type {} is not callable", found.kind.as_str())
                    }
                    (UsedAs::Cloned, _) => {
                        format!("clone needs an object, and this is {}", found.kind.as_str())
                    }
                    (UsedAs::AsAMethodName, Some(class)) => format!(
                        "a method name has to be a string, and this is an object of {class}"
                    ),
                    (UsedAs::AsAMethodName, None) => format!(
                        "a method name has to be a string, and this is {}",
                        found.kind.as_str()
                    ),
                    (UsedAs::AsAClassName, _) => format!(
                        "a class name has to be an object or a string, and this is {}",
                        found.kind.as_str()
                    ),
                },
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[IMPOSSIBLE_USE]
    }

    fn about(&self) -> &'static str {
        "A value used in a way no value of its kind allows, such as calling an \
            object without `__invoke` or indexing one that is not an `ArrayAccess`."
    }
}
