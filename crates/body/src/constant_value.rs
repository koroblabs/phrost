//! Whether an expression is made of constants alone, and which.
//!
//! What PHP accepts as a parameter's default, less the few forms whose value depends on where they
//! are written: `self::X` and `__CLASS__` mean another thing in another file.

use phrost_hir::{
    ExprId, FileHir, NameRefId,
    body::{ArrayElementKind, ClassTarget, ExprData},
};
use phrost_model::{Name, TextRange};

use crate::walk::visit_expression;

/// One constant an expression names.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NamedConstant {
    /// `X::NAME`, an enum's case and `X::class` among them, by the reference to the class.
    OfAClass {
        class: NameRefId,
        name: Name,
    },
    Global(NameRefId),
}

/// The constants `expr` names, or `None` where something in it is not constant. A literal's text is
/// not known here, so each one is handed to `is_plain`.
pub fn constants_only(
    hir: &FileHir,
    expr: ExprId,
    is_plain: impl Fn(TextRange) -> bool,
) -> Option<Vec<NamedConstant>> {
    let mut found = Some(Vec::new());
    visit_expression(hir, expr, &mut |hir, id| {
        let named = match hir.expr(id) {
            ExprData::Literal { range, .. } if is_plain(*range) => return,
            ExprData::ArrayLiteral { .. }
            | ExprData::ArrayElement {
                kind: ArrayElementKind::LiteralKey { .. } | ArrayElementKind::ComputedKey { .. },
                ..
            }
            | ExprData::Signed { .. }
            | ExprData::Arithmetic { .. } => return,
            ExprData::ClassConstAccess {
                class: ClassTarget::Named(class),
                name: Some(name),
                ..
            } => Some(NamedConstant::OfAClass {
                class: *class,
                name: name.clone(),
            }),
            ExprData::ConstantAccess { name, .. } => Some(NamedConstant::Global(*name)),
            _ => None,
        };
        match (named, &mut found) {
            (Some(named), Some(all)) => all.push(named),
            _ => found = None,
        }
    });
    found
}
