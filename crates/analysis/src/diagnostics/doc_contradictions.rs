//! A docblock type the native hint beside it rules out, and a parameter's docblock that leaves out
//! the null its hint takes. See [`doc_contradictions`](phrost_view::IndexView::doc_contradictions).
//!
//! The first is reported by default: a docblock no call can honour is a mistake in one that was
//! written, the way [`super::docblocks`]'s redundant type is. The second is a house standard --
//! the hint already holds the null to the body, so nothing reads the narrower docblock -- and is
//! named in `phrost.toml` by a project that wants its docblocks complete.

use phrost_view::{DocContradictionKind, IndexView};

use super::{Check, Diagnostic, Severity};

pub(crate) const DOC_CONTRADICTS_HINT: &str = "doc-contradicts-hint";
pub(crate) const DOC_PARAM_OMITS_NULL: &str = "doc-param-omits-null";
pub(crate) const DOC_CONTRADICTS_VALUE: &str = "doc-contradicts-value";
pub(crate) const DOC_VAR_OMITS_NULL: &str = "doc-var-omits-null";

/// A local's `@var` that takes a null off its value. Asked for: see
/// [`annotated_nulls`](phrost_view::annotated_nulls) for why it is not on by default, and for the
/// production `TypeError` it is there to catch.
pub(super) struct DocVarOmitsNull;

impl Check for DocVarOmitsNull {
    fn asked_for(&self) -> Option<&'static str> {
        Some(DOC_VAR_OMITS_NULL)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.annotated_nulls() {
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: DOC_VAR_OMITS_NULL,
                message: format!(
                    "@var {} ${} leaves out the null this may be: {}",
                    found.annotation, found.variable, found.given
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[DOC_VAR_OMITS_NULL]
    }

    fn about(&self) -> &'static str {
        "A local's `@var` that leaves out the null its value may be, which in \
         production becomes a `TypeError`."
    }
}

pub(super) struct DocContradictsHint;

/// A class constant's `@var` its own value is outside, reported by default for the first check's
/// reason: the documentation describes a constant that does not exist.
pub(super) struct DocContradictsValue;

impl Check for DocContradictsValue {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.doc_contradictions() {
            if found.kind != DocContradictionKind::ValueRuledOut {
                continue;
            }
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: DOC_CONTRADICTS_VALUE,
                message: format!(
                    "@var {} does not admit the constant's value {}",
                    found.doc, found.native
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[DOC_CONTRADICTS_VALUE]
    }

    fn about(&self) -> &'static str {
        "A class constant whose `@var` does not admit the constant's own value."
    }
}

pub(super) struct DocParamOmitsNull;

impl Check for DocContradictsHint {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.doc_contradictions() {
            if found.kind != DocContradictionKind::RuledOut {
                continue;
            }
            let tag = match &found.parameter {
                Some(name) => format!("@param {} ${name}", found.doc),
                None => format!("@return {}", found.doc),
            };
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: DOC_CONTRADICTS_HINT,
                message: format!(
                    "{tag} contradicts the native {}: no value is both",
                    found.native
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[DOC_CONTRADICTS_HINT]
    }

    fn about(&self) -> &'static str {
        "A `@param` or `@return` type that the native hint beside it rules out, so no \
         value satisfies both."
    }
}

impl Check for DocParamOmitsNull {
    fn asked_for(&self) -> Option<&'static str> {
        Some(DOC_PARAM_OMITS_NULL)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.doc_contradictions() {
            let (DocContradictionKind::OmitsNull, Some(name)) = (found.kind, &found.parameter)
            else {
                continue;
            };
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: DOC_PARAM_OMITS_NULL,
                message: format!(
                    "@param {} ${name} leaves out the null the native {} takes",
                    found.doc, found.native
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[DOC_PARAM_OMITS_NULL]
    }

    fn about(&self) -> &'static str {
        "A `@param` that leaves out the null its native hint takes, such as `@param \
         string $a` over `?string $a`."
    }
}
