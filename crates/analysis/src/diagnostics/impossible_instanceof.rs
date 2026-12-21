//! An `instanceof` no value of the subject's type can pass.
//!
//! A warning rather than an error: PHP runs it and answers `false`. What is wrong is the branch it
//! guards, which never runs -- usually a test left behind when a type was narrowed, or one written
//! against the wrong class. See
//! [`impossible_instanceofs`](phrost_view::IndexView::impossible_instanceofs) for when two classes
//! can never meet.
//!
//! Asked for, not on by default, and the reason is that "never" is the one claim every imprecision
//! upstream turns into a false finding. Measured on Symfony, WordPress and Laravel: 60 sites, and
//! besides the docblocks that say less than the code handles (`@param string $content` tested
//! against `View`) three shapes that are phrost's own -- a `catch` variable not joined with the
//! value it had before the `try`, so `$e = null; try {} catch (\Exception $e) {}` reads as only
//! `null` after it; a `$this` inside a closure the code rebinds; and a branch whose value is not
//! known dropping out of a join, so `$result = $fake(); if (...) { $result = new A(); }` reads as
//! only `A`. Each is harmless where a type is used to find a member, and wrong here.

use phrost_view::IndexView;

use super::{Check, Diagnostic, Severity};

pub(crate) const IMPOSSIBLE_INSTANCEOF: &str = "impossible-instanceof";

pub(super) struct ImpossibleInstanceof;

impl Check for ImpossibleInstanceof {
    fn asked_for(&self) -> Option<&'static str> {
        Some(IMPOSSIBLE_INSTANCEOF)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.impossible_instanceofs() {
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: IMPOSSIBLE_INSTANCEOF,
                message: format!(
                    "this is always false: the value is {} here, which is never a {}",
                    found.held, found.class
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[IMPOSSIBLE_INSTANCEOF]
    }

    fn about(&self) -> &'static str {
        "An `instanceof` test that no value of the subject's type can pass, so the \
            branch it guards never runs."
    }
}
