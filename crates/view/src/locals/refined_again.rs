//! The guards a kind test was written after, applied again once the kind test said what the value
//! is.
//!
//! `'' !== $value && is_string($value)` is how a coercion over `mixed` is written. The first guard
//! ruled out `''` about a value nothing described -- and `mixed` has no operand for it to take
//! away, so it answered `mixed` -- and only then did `is_string` say the value was a string. Read in
//! that order the `''` was forgotten: the branch returned a `string` where the declaration promised
//! a `non-empty-string`, and the check said so about code that is right. Once the kind test has
//! turned `mixed` into something with operands, the guards it sat on are asked again, and they can
//! now say what they meant.

use phrost_body::{PathRoot, ValuePath};
use phrost_hir::FileHir;
use phrost_hir::body::ExprData;
use phrost_model::{BuiltinTy, TextSize};

use crate::{resolve::Held, view::IndexView};

impl IndexView<'_> {
    /// `narrowed` with every guard `of` was built from applied again, innermost last. Only the
    /// guards that take something away and claim nothing beside it -- a sentinel and an empty
    /// string -- since those are the ones `mixed` made powerless.
    pub(crate) fn refined_again(&self, hir: &FileHir, of: &ValuePath, narrowed: Held) -> Held {
        let mut held = narrowed;
        let mut path = of;
        while path.steps.is_empty() {
            match &path.root {
                PathRoot::NotEmptyString { of, at, like } => {
                    held = self.not_an_empty_string(*at, hir, held, *like);
                    path = of;
                }
                PathRoot::NotNull { of, at, refused } => {
                    let Some(without) = self.without_sentinels(*at, hir, held.clone(), *refused)
                    else {
                        return held;
                    };
                    held = without;
                    path = of;
                }
                _ => break,
            }
        }
        held
    }

    /// What a guard that ruled out `''` leaves of `held` -- and, for a needle the value was found
    /// to start with, end with or contain, whatever its text holds.
    pub(crate) fn not_an_empty_string(
        &self,
        at: TextSize,
        hir: &FileHir,
        held: Held,
        like: Option<phrost_hir::ExprId>,
    ) -> Held {
        let holding = match like.map(|like| hir.expr(like)) {
            None => BuiltinTy::NonEmptyString,
            Some(ExprData::Literal { range, .. }) => self.literal_string_holds(at, *range),
            // The haystack of a loose `in_array`: what its weakest string holds.
            Some(ExprData::ArrayLiteral { elements, .. }) => {
                self.loosely_found_among(hir, hir.expr_list(*elements))
            }
            Some(_) => BuiltinTy::String,
        };
        match holding {
            BuiltinTy::String => held,
            holding => self.with_strings_holding(at, hir, held, holding),
        }
    }
}
