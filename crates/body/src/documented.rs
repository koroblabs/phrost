//! A parameter whose docblock may name subclasses of the class its hint names.
//!
//! This layer has no class hierarchy, so it cannot tell `@param Identifier` over `Node $node` -- a
//! subclass, read over the hint -- from `@param Other` over the same hint, a competing claim the
//! hint wins. It names the pair and the view decides; see `PathRoot::DocumentedParameter`.

use phrost_hir::{FileHir, NameRefId, ParamData, TypeRefData, TypeRefId};

/// The hint and the docblock of a parameter whose docblock names classes beside a hint naming one,
/// when the hint won the plain ranking and the docblock is not merely restating it.
///
/// Restating is the commonest docblock there is -- `@param FormStateInterface $form_state` over the
/// same hint -- and lowering does not intern, so the two are different ids naming one class. Left
/// in, every use of such a parameter would resolve both names and climb the whole ancestry to
/// learn the hint was right, so the written names are compared here first.
pub(crate) fn documented_subclasses(
    hir: &FileHir,
    param: &ParamData,
) -> Option<(TypeRefId, TypeRefId)> {
    let (native, doc) = (param.type_ref?, param.doc_type_ref?);
    let refined = phrost_hir::refined_type_ref(hir, Some(native), Some(doc));
    let named = one_class(hir, native)?;
    (refined == Some(native)
        && doc != native
        && only_classes(hir, doc)
        && !restates(hir, named, doc))
    .then_some((native, doc))
}

/// The class a hint names, nullable or not.
fn one_class(hir: &FileHir, id: TypeRefId) -> Option<NameRefId> {
    match hir.type_ref(id) {
        TypeRefData::Named(name) => Some(*name),
        TypeRefData::Nullable(inner) => one_class(hir, *inner),
        _ => None,
    }
}

/// Whether a docblock names nothing but classes, with or without arguments, and `null`.
fn only_classes(hir: &FileHir, id: TypeRefId) -> bool {
    match hir.type_ref(id) {
        TypeRefData::Named(_) | TypeRefData::Generic { .. } => true,
        TypeRefData::Builtin(phrost_model::BuiltinTy::Null) => true,
        TypeRefData::Nullable(inner) => only_classes(hir, *inner),
        TypeRefData::Union(parts) => hir
            .type_ref_list(*parts)
            .iter()
            .all(|&part| only_classes(hir, part)),
        _ => false,
    }
}

/// Whether every class a docblock names is the hint's own class, written the same way.
fn restates(hir: &FileHir, native: NameRefId, doc: TypeRefId) -> bool {
    let same = |name: NameRefId| {
        let (a, b) = (hir.name_ref(name), hir.name_ref(native));
        a.anchor == b.anchor && a.path.as_str().eq_ignore_ascii_case(b.path.as_str())
    };
    match hir.type_ref(doc) {
        TypeRefData::Named(name) => same(*name),
        TypeRefData::Builtin(phrost_model::BuiltinTy::Null) => true,
        TypeRefData::Nullable(inner) => restates(hir, native, *inner),
        TypeRefData::Union(parts) => hir
            .type_ref_list(*parts)
            .iter()
            .all(|&part| restates(hir, native, part)),
        _ => false,
    }
}
