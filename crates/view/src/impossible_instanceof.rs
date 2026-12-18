//! Where an `instanceof` can never hold, given what the value is at that point.
//!
//! PHPStan's `instanceof.alwaysFalse`. Each alternative the value may be is asked whether some
//! object of it could be an instance of the class named, and the site is reported only when none
//! could. A class can be an instance of an unrelated class only through a subclass that is both,
//! which single inheritance rules out between two classes, `final` rules out below the value's
//! class, and -- for an interface the value is typed as -- a `final` target that does not implement
//! it rules out too. Two interfaces, or a class and an interface it does not implement, can always
//! meet in a subclass nobody wrote yet, and stay silent.
//!
//! A scalar, a null or an array is never an instance of anything. A value whose class is not known,
//! or whose ancestry the index does not hold whole, answers "could be", because "unrelated" is then a
//! gap rather than a fact.

use phrost_hir::{FileHir, body::ExprData};
use phrost_model::{BuiltinTy, Name, TextRange, TextSize};
use phrost_sema::ClassKind;

use crate::{
    resolve::Held,
    view::{FOLLOW_LIMIT, IndexView},
};

/// How deep a hierarchy is followed before it counts as unknown.
const DEPTH: u8 = 16;

/// An `instanceof` that is false on every run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ImpossibleInstanceof {
    /// The whole `instanceof` expression.
    pub range: TextRange,
    /// What the value is there, rendered.
    pub held: String,
    /// The class it is tested against, fully qualified.
    pub class: Name,
}

impl IndexView<'_> {
    /// Every `instanceof` in the current file that the value's type rules out.
    pub fn impossible_instanceofs(&self) -> Vec<ImpossibleInstanceof> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        let mut out = Vec::new();

        phrost_body::visit_every_expression(hir, &mut |hir, expr| {
            let ExprData::Instanceof {
                value,
                class,
                range,
            } = hir.expr(expr)
            else {
                return;
            };
            let at = hir.expr(*value).range().start();
            let Some(target) = self.class_of_target(at, hir, *class) else {
                return;
            };
            let Some(path) = phrost_body::value_path_of(hir, *value) else {
                return;
            };
            let Some(held) = self.resolve_path(at, hir, &path, FOLLOW_LIMIT) else {
                return;
            };
            if !self.never_an_instance(at, hir, &held, target.as_str()) {
                return;
            }
            let Some(rendered) = self.render_held(at, hir, &held, crate::variables::Naming::Short)
            else {
                return;
            };
            out.push(ImpossibleInstanceof {
                range: *range,
                held: rendered,
                class: target,
            });
        });

        out
    }

    /// Whether no alternative of `held` can be an instance of `target`.
    fn never_an_instance(&self, at: TextSize, hir: &FileHir, held: &Held, target: &str) -> bool {
        let Some(above) = self.class_header(target) else {
            return false;
        };
        if above.kind == ClassKind::Trait || !self.ancestry_is_known(target, DEPTH) {
            return false;
        }
        let alternatives = self.alternatives(hir, held);
        !alternatives.is_empty()
            && alternatives
                .iter()
                .all(|one| self.alternative_is_never(at, hir, one, &above))
    }

    fn alternative_is_never(
        &self,
        at: TextSize,
        hir: &FileHir,
        one: &Held,
        target: &crate::location::ClassHeader,
    ) -> bool {
        match one {
            Held::Builtin(builtin) => matches!(
                builtin,
                BuiltinTy::Null
                    | BuiltinTy::Int
                    | BuiltinTy::Float
                    | BuiltinTy::String
                    | BuiltinTy::NonEmptyString
                    | BuiltinTy::NonFalsyString
                    | BuiltinTy::Bool
                    | BuiltinTy::True
                    | BuiltinTy::False
                    | BuiltinTy::Array
            ),
            Held::ListOf(_) | Held::MapOf { .. } | Held::Record(_) => true,
            Held::Class(_) | Held::Written(_) | Held::Stored { .. } => {
                // A spelled scalar arrives as a written or stored builtin, and is the arm above.
                if let Some(builtin) = self.scalar_named(hir, one) {
                    return self.alternative_is_never(at, hir, &Held::Builtin(builtin), target);
                }
                let Some(class) = self.class_of_held(at, hir, one) else {
                    return false;
                };
                self.classes_never_meet(class.as_str(), target)
            }
            _ => false,
        }
    }

    /// Whether no object of `class` can be an instance of `target`.
    fn classes_never_meet(&self, class: &str, target: &crate::location::ClassHeader) -> bool {
        let to = target.fqn.as_str();
        if class.eq_ignore_ascii_case(to)
            || self.descends_from(class, to, DEPTH)
            || self.descends_from(to, class, DEPTH)
        {
            return false;
        }
        let Some(header) = self.class_header(class) else {
            return false;
        };
        if header.kind == ClassKind::Trait || !self.ancestry_is_known(class, DEPTH) {
            return false;
        }
        let sealed = |header: &crate::location::ClassHeader| {
            header.is_final || header.kind == ClassKind::Enum
        };
        let a_class = |header: &crate::location::ClassHeader| {
            matches!(header.kind, ClassKind::Class | ClassKind::Enum)
        };
        (a_class(&header) && a_class(target)) || sealed(&header) || sealed(target)
    }
}
