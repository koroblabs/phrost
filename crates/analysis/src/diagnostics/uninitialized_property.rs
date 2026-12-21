//! A typed property nothing initialises before it can be read. See
//! [`uninitialized_properties`](phrost_view::IndexView::uninitialized_properties).
//!
//! Asked for, not on by default: an object a library hydrates is initialised by code the class
//! does not contain, which is why PHPStan's `checkUninitializedProperties` is opt-in too.

use phrost_view::IndexView;

use super::{Check, Diagnostic, Severity};

pub(crate) const UNINITIALIZED_PROPERTY: &str = "uninitialized-property";

pub(super) struct UninitializedProperty;

impl Check for UninitializedProperty {
    fn asked_for(&self) -> Option<&'static str> {
        Some(UNINITIALIZED_PROPERTY)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.uninitialized_properties() {
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: UNINITIALIZED_PROPERTY,
                message: format!(
                    "${} is typed and nothing initialises it: reading it before a write is an \
                     Error. Give it a default or assign it in the constructor",
                    found.property
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[UNINITIALIZED_PROPERTY]
    }

    fn about(&self) -> &'static str {
        "A typed property with no default that no constructor assigns, so reading it before a \
        write throws an Error."
    }
}
