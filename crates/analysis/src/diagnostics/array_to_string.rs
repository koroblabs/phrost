//! An array where PHP converts the value to a string.
//!
//! `Array to string conversion` is a warning and the line runs, printing the word `Array` -- see
//! [`arrays_converted_to_string`](phrost_view::IndexView::arrays_converted_to_string) for where PHP
//! converts, every place checked against PHP 8.6.1. A warning here as well: the line runs and is
//! wrong, rather than stopping.
//!
//! Two codes, because they are two claims. A value that is an array is converted on every run that
//! reaches the line. One that only *may* be -- `string|array` -- is converted on the runs that hand
//! it an array, which is a fact about callers, and most such unions on real code are a declaration
//! wider than any caller: a container parameter declared as every kind a config value can be, a
//! superglobal element, `preg_replace` over a subject typed `string|array`. That one is asked for,
//! the way `member-on-part-of-union` is, and is PHPStan's level-7 reading of the same site.

use phrost_view::IndexView;

use super::{Check, Diagnostic, Severity};

pub(crate) const ARRAY_TO_STRING: &str = "array-to-string";
pub(crate) const POSSIBLY_ARRAY_TO_STRING: &str = "possibly-array-to-string";

pub(super) struct ArrayToString;

impl Check for ArrayToString {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.arrays_converted_to_string() {
            if !found.certain {
                continue;
            }
            let held = found.rendered.as_deref().unwrap_or("an array");
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: ARRAY_TO_STRING,
                message: format!("{held} is converted to a string, which prints `Array`"),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[ARRAY_TO_STRING]
    }

    fn about(&self) -> &'static str {
        "An array converted to a string, which prints the word `Array` and raises a \
         warning."
    }
}

pub(super) struct PossiblyArrayToString;

impl Check for PossiblyArrayToString {
    fn asked_for(&self) -> Option<&'static str> {
        Some(POSSIBLY_ARRAY_TO_STRING)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.arrays_converted_to_string() {
            if found.certain {
                continue;
            }
            let held = found.rendered.as_deref().unwrap_or("this");
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: POSSIBLY_ARRAY_TO_STRING,
                message: format!(
                    "{held} may be an array, and converted to a string it prints `Array`"
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[POSSIBLY_ARRAY_TO_STRING]
    }

    fn about(&self) -> &'static str {
        "A value that may be an array, such as `string|array`, converted to a string, \
         which prints `Array` on the runs that hand it an array."
    }
}
