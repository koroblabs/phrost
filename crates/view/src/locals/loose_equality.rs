//! What a value is once a loose equality with a string literal held.
//!
//! `if ($key == 'foo')` on a `string|int`: on PHP 8 a number meets a string that spells no number as
//! a string, so `5 == 'foo'` compares `"5"` with `"foo"` and fails -- no `int` or `float` passes,
//! and neither does an array, null, or `false` (`'foo'` is truthy). What is left is the string, and
//! `true`, and an object with `__toString`. Against a string that does spell a number, `1 == '1'`
//! holds and only null is gone -- and `false` too unless the string is `'0'`, the one falsy one.

use phrost_hir::{ExprId, FileHir, body::ExprData};
use phrost_model::{BuiltinTy, TextSize};

use crate::{resolve::Held, view::IndexView};

impl IndexView<'_> {
    /// `held` with what a loose equality with `literal` that held rules out of it taken off.
    ///
    /// `None` where the value was exactly null, which no non-empty string equals. A literal whose
    /// text this cannot read exactly -- an escape, a closed file -- leaves the value as it was.
    pub(crate) fn loosely_equal_to(
        &self,
        at: TextSize,
        hir: &FileHir,
        held: Held,
        literal: ExprId,
    ) -> Option<Held> {
        let Some(text) = self.literal_text(hir, literal) else {
            return Some(held);
        };
        if Self::spells_a_number(text) {
            let refused = match text {
                "0" => phrost_body::Refused::NullOnly,
                _ => phrost_body::Refused::TheSentinels,
            };
            return self.without_sentinels(at, hir, held, refused);
        }
        let held = self.without_sentinels(at, hir, held, phrost_body::Refused::TheSentinels)?;
        Some(self.none_of_kinds(
            at,
            hir,
            held,
            &[BuiltinTy::Int, BuiltinTy::Float, BuiltinTy::Array],
        ))
    }

    /// The text a string literal holds, where it is written plainly enough to read exactly.
    pub(crate) fn literal_text<'t>(&'t self, hir: &FileHir, literal: ExprId) -> Option<&'t str> {
        let ExprData::Literal { range, .. } = hir.expr(literal) else {
            return None;
        };
        let text = self.text_in(*range)?;
        let inner = match text.strip_prefix('\'') {
            Some(rest) => rest.strip_suffix('\'')?,
            None => text.strip_prefix('"')?.strip_suffix('"')?,
        };
        (!inner.is_empty() && !inner.contains(['\\', '$'])).then_some(inner)
    }

    /// Whether PHP reads a string as a number: optional surrounding whitespace, a sign, digits with
    /// an optional fraction, and an optional exponent. Not `inf` or `nan`, which `f64` would take.
    pub(crate) fn spells_a_number(text: &str) -> bool {
        let text = text.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
        let text = text.strip_prefix(['+', '-']).unwrap_or(text);
        let (mantissa, exponent) = match text.find(['e', 'E']) {
            Some(at) => (&text[..at], Some(&text[at + 1..])),
            None => (text, None),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
        let mantissa_ok =
            digits(whole) && digits(fraction) && !(whole.is_empty() && fraction.is_empty());
        let exponent_ok = exponent.is_none_or(|exponent| {
            let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            !exponent.is_empty() && digits(exponent)
        });
        mantissa_ok && exponent_ok
    }
}
