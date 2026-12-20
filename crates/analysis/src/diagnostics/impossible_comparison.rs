//! A strict comparison or `match` arm whose literal the subject's listed values leave out. See
//! [`impossible_comparisons`](phrost_view::IndexView::impossible_comparisons).
//!
//! Asked for, not on by default, with its siblings `impossible-type-check` and
//! `impossible-instanceof`: "never" is the claim every imprecision upstream turns into a false
//! finding, and whether a project wants them is the project's to say.

use phrost_view::IndexView;

use super::{Check, Diagnostic, Severity};

pub(crate) const IMPOSSIBLE_COMPARISON: &str = "impossible-comparison";

pub(super) struct ImpossibleComparison;

impl Check for ImpossibleComparison {
    fn asked_for(&self) -> Option<&'static str> {
        Some(IMPOSSIBLE_COMPARISON)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.impossible_comparisons() {
            let message = match (found.arm, found.always) {
                (true, _) => format!(
                    "this arm is never taken: the subject is {} here, and never {}",
                    found.held, found.literal
                ),
                (false, always) => format!(
                    "this is always {always}: the value is {} here, and never {}",
                    found.held, found.literal
                ),
            };
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: IMPOSSIBLE_COMPARISON,
                message,
                unnecessary: false,
                deprecated: false,
            });
        }
    }
}
