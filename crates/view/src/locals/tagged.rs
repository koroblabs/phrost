//! A union of shapes told apart by what one key holds -- a tagged union -- narrowed by a
//! comparison of that key.
//!
//! `@param array{type: 'Illust', image_url: string}|array{type: 'Novel', cover_url: string}` is how
//! a PHPDoc writes a sum type, and `match ($work['type'])` is how the code takes it apart. The
//! comparison is about the slot; what the reader needs is the claim about the container, so that
//! the arm reading `image_url` is reading the one shape that has it. The array counterpart of
//! `MemberKind`, which does the same for a union of classes told apart by a property.

use phrost_hir::{FileHir, TypeRefData};
use phrost_model::{LiteralTy, TextSize};

use super::identity::Spelled;
use crate::{IndexView, resolve::Held};

impl IndexView<'_> {
    /// What `held` is once its slot `key` was found to be the literal (`holds`) or not to be it.
    ///
    /// Of each arm of the union: where the comparison held, an arm whose slot lists values and
    /// none of them is the literal is gone; where it failed, an arm whose slot is required and can
    /// be nothing but the literal is gone. Every other arm stays -- one that is not a shape, one
    /// that does not name the key (a shape may hold keys it does not list), one whose slot is a
    /// whole kind. A loose comparison, which is what a `switch` makes, is read only where it cannot
    /// convert: a string that spells a number meets `'01'` as readily as `'1'`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn slot_is(
        &self,
        offset: TextSize,
        hir: &FileHir,
        held: Held,
        key: &str,
        literal: phrost_hir::ExprId,
        holds: bool,
        strict: bool,
    ) -> Held {
        let Some(value) = self.literal_value(hir, literal) else {
            return held;
        };
        if !strict && matches!(value, Spelled::String(text) if Self::spells_a_number(text)) {
            return held;
        }
        self.narrowed_union(offset, hir, held, &|operand| {
            let Some((listed, optional)) = self.slot_values(hir, &operand.held, key) else {
                return Some(operand.held);
            };
            // Loose against a value of the other kind converts, so it settles nothing.
            let comparable = |literal: &LiteralTy| {
                strict
                    || matches!(
                        (value, literal),
                        (Spelled::String(_), LiteralTy::String(_))
                            | (
                                Spelled::Int(_),
                                LiteralTy::Int(_) | LiteralTy::IntRange { .. }
                            )
                    )
            };
            if !listed.iter().all(comparable) {
                return Some(operand.held);
            }
            let kept = match holds {
                true => listed.iter().any(|literal| value.fits(literal)),
                false => optional || !listed.iter().all(|literal| value.is(literal)),
            };
            kept.then_some(operand.held)
        })
    }

    /// The values one arm's slot `key` lists, and whether the key is optional; `None` where the
    /// arm is not a shape naming the key, or the slot is not a list of values.
    fn slot_values(&self, hir: &FileHir, held: &Held, key: &str) -> Option<(Vec<LiteralTy>, bool)> {
        let mut listed = Vec::new();
        let (complete, optional) = match held {
            Held::Written(id) => {
                let TypeRefData::Shape { fields, .. } = hir.type_ref(*id) else {
                    return None;
                };
                let (ty, optional) =
                    hir.type_ref_list(*fields).iter().find_map(|field| {
                        match hir.type_ref(*field) {
                            TypeRefData::ShapeField {
                                key: named,
                                optional,
                                ty,
                            } if named.as_str() == key => Some((*ty, *optional)),
                            _ => None,
                        }
                    })?;
                (Self::written_values(hir, ty, &mut listed), optional)
            }
            Held::Stored { ty, .. } => {
                let (ty, optional) = self.skeleton.types().shape_field(*ty, key)?;
                (self.stored_values(ty, &mut listed), optional)
            }
            _ => return None,
        };
        (complete && !listed.is_empty()).then_some((listed, optional))
    }
}
