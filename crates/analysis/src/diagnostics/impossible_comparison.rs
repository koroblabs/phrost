//! A strict comparison or `match` arm whose literal the subject's listed values leave out. See
//! [`impossible_comparisons`](phrost_view::IndexView::impossible_comparisons).
//!
//! On by default, unlike its siblings `impossible-type-check` and `impossible-instanceof`. "Never"
//! is the claim every imprecision upstream turns into a false finding, which is why it started
//! asked-for -- and it was switched on once six projects (Symfony, WordPress, Laravel, BookStack,
//! psl and an application) read zero findings with it, after the flow readers its first run
//! exposed were fixed. A finding here is a value the flow settled, never two literals side by side.

use phrost_view::IndexView;

use super::{Check, Diagnostic, Severity};

pub(crate) const IMPOSSIBLE_COMPARISON: &str = "impossible-comparison";

pub(super) struct ImpossibleComparison;

impl Check for ImpossibleComparison {
    fn asked_for(&self) -> Option<&'static str> {
        None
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

    fn codes(&self) -> &'static [&'static str] {
        &[IMPOSSIBLE_COMPARISON]
    }

    fn about(&self) -> &'static str {
        "A strict comparison or `match` arm against a literal that the value's \
            known possibilities leave out, so it can never match."
    }
}
