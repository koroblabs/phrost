//! An array where PHP converts the value to a string.
//!
//! `Array to string conversion` is a warning and not an error: the line runs and prints the word
//! `Array`, which is never what anybody meant -- an `implode()` forgotten, an element meant and the
//! row taken. Checked against PHP 8.6.1 in every place `phrost_body::converted_to_string` lists.
//!
//! Apart from [`impossible_uses`](Self::impossible_uses), which is about `Error`s: an object with no
//! `__toString` stops the line, and this does not.
//!
//! # Certain and possible
//!
//! A value that is an array on every path is one answer; a union with an array among its operands --
//! `str_replace()` handed an `array|string` subject hands one back -- or an array that may be null
//! is the other, and the checks above this give the two different codes. `mixed`, `iterable` and
//! `callable` name no array on their own and are not read as one.

use phrost_model::{BuiltinTy, TextRange};

use crate::view::{FOLLOW_LIMIT, IndexView};

/// One array converted to a string.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ArrayToString {
    /// The value converted, which is what a report underlines.
    pub range: TextRange,
    /// What it holds, rendered.
    pub rendered: Option<String>,
    /// An array on every path, rather than one operand of a union.
    pub certain: bool,
}

impl IndexView<'_> {
    /// Every array in the current file that PHP converts to a string where it stands.
    pub fn arrays_converted_to_string(&self) -> Vec<ArrayToString> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        phrost_body::converted_to_string(hir)
            .into_iter()
            .filter_map(|expr| self.an_array_converted(hir, expr))
            .collect()
    }

    fn an_array_converted(
        &self,
        hir: &phrost_hir::FileHir,
        expr: phrost_hir::ExprId,
    ) -> Option<ArrayToString> {
        let range = hir.expr(expr).range();
        let path = phrost_body::value_path_of(hir, expr)?;
        let held = self.resolve_path(range.start(), hir, &path, FOLLOW_LIMIT)?;
        let certain = match self.kind_of_held(hir, &held) {
            // A null converts to the empty string and says nothing, so `?array` is an array on
            // the paths that did not hand a null, and only those.
            Some(BuiltinTy::Array) => {
                self.null_reach_of(hir, &held) == crate::SentinelReach::Impossible
            }
            Some(_) => return None,
            None => {
                let operands = self.union_operands(range.start(), hir, &held)?;
                if !operands
                    .iter()
                    .any(|operand| operand.kind == Some(BuiltinTy::Array))
                {
                    return None;
                }
                false
            }
        };
        Some(ArrayToString {
            range,
            rendered: self.render_held(range.start(), hir, &held, crate::variables::Naming::Short),
            certain,
        })
    }
}
