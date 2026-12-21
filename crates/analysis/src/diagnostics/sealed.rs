//! A class that extends one the author closed.
//!
//! `Class Cents cannot extend final class Money` is a fatal at class load, so the file does not run
//! at all -- and what forbids it is written in another file, which is why an index answers it and a
//! linter cannot. The shape it is for is a parent made `final` while a subclass was already
//! written: one file changed, another stopped loading.

use phrost_view::IndexView;

use super::{Check, Diagnostic, Severity};

pub(crate) const SEALED_PARENT: &str = "sealed-parent";
pub(crate) const UNLISTED_INHERITOR: &str = "unlisted-inheritor";

pub(super) struct SealedParent;

impl Check for SealedParent {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.sealed_parents() {
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Error,
                code: SEALED_PARENT,
                message: format!("{} is final and cannot be extended", found.parent),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[SEALED_PARENT]
    }

    fn about(&self) -> &'static str {
        "A class that extends a final class, which is a fatal error when it loads."
    }
}

/// A class extending or implementing one whose `@phpstan-sealed` or `@psalm-inheritors` does not
/// name it.
///
/// A warning rather than `sealed-parent`'s error: PHP loads the class, and what it breaks is the
/// docblock's claim -- every `instanceof` guard that reads the list as the whole of what the value
/// can be. PHPStan and Psalm report the same declaration.
pub(super) struct UnlistedInheritor;

impl Check for UnlistedInheritor {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.unlisted_inheritors() {
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: UNLISTED_INHERITOR,
                message: format!(
                    "{} is not among the classes {} allows to extend it",
                    found.class, found.parent
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[UNLISTED_INHERITOR]
    }

    fn about(&self) -> &'static str {
        "A class that extends or implements one whose `@phpstan-sealed` or `@psalm-inheritors` \
        list does not name it."
    }
}
