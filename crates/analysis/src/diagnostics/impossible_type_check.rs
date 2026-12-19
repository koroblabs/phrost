//! A type predicate no value of the subject's type can pass. See
//! [`impossible_type_checks`](phrost_view::IndexView::impossible_type_checks).
//!
//! Asked for, not on by default, for [`impossible_instanceof`](super::impossible_instanceof)'s
//! reason: "never" is the claim every imprecision upstream turns into a false finding.

use phrost_view::IndexView;

use super::{Check, Diagnostic, Severity};

pub(crate) const IMPOSSIBLE_TYPE_CHECK: &str = "impossible-type-check";

pub(super) struct ImpossibleTypeCheck;

impl Check for ImpossibleTypeCheck {
    fn asked_for(&self) -> Option<&'static str> {
        Some(IMPOSSIBLE_TYPE_CHECK)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.impossible_type_checks() {
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: IMPOSSIBLE_TYPE_CHECK,
                message: format!(
                    "this is always false: the value is {} here, which {}() never accepts",
                    found.held, found.predicate
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }
}
