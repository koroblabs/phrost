//! A strict comparison with a literal that no value the subject may hold can pass.
//!
//! PHPStan's `identical.alwaysFalse` and `match.alwaysFalse`, for the one shape a type layer that
//! keeps values can settle: the subject is a list of values -- `'asc'|'desc'`, `0|1|2`, a range --
//! and the literal is none of them. `$dir === 'up'` is then false on every run, `$dir !== 'up'`
//! true, and a `match` arm for `'up'` is never taken.
//!
//! Only where *every* alternative is a value. One that is a whole kind (`'auto'|int`), a `mixed`,
//! or anything nothing resolves may be the literal, and a kind that merely differs (`int` against
//! `'5'`) is left alone too: a docblock says what a value should be, PHP holds it to nothing, and
//! the comparison is often the code that checks. A value list is a claim specific enough that a
//! literal outside it is a typo or a case the list forgot. The subject is read where the comparison
//! is, so what earlier branches ruled out counts: the third arm of a `match` on `'asc'|'desc'` meets
//! what the first two left.

use phrost_hir::{
    ExprId, FileHir,
    body::{CompareOp, ExprData},
};
use phrost_model::{LiteralTy, TextRange};

use crate::{
    locals::identity::Spelled,
    view::{FOLLOW_LIMIT, IndexView},
};

/// A comparison whose answer is the same on every run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ImpossibleComparison {
    /// The comparison, or the `match` arm's value.
    pub range: TextRange,
    /// What the subject is there, rendered.
    pub held: String,
    /// The literal, as a docblock writes it.
    pub literal: String,
    /// `true` for `!==`, which the same subject makes always true; `false` for `===` and a `match`
    /// arm, always false.
    pub always: bool,
    /// A `match` arm rather than a written comparison.
    pub arm: bool,
}

impl IndexView<'_> {
    /// Every strict comparison and `match` arm in the current file whose literal the subject's
    /// listed values leave out.
    pub fn impossible_comparisons(&self) -> Vec<ImpossibleComparison> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        let mut out = Vec::new();
        phrost_body::visit_every_expression(hir, &mut |hir, expr| match hir.expr(expr) {
            ExprData::Comparison {
                operator: operator @ (CompareOp::Identical | CompareOp::NotIdentical),
                left,
                right,
                range,
            } => {
                let (subject, literal) = match self.literal_value(hir, *right) {
                    Some(_) => (*left, *right),
                    None => (*right, *left),
                };
                if let Some((held, literal)) = self.never_the_literal(hir, subject, literal) {
                    out.push(ImpossibleComparison {
                        range: *range,
                        held,
                        literal,
                        always: *operator == CompareOp::NotIdentical,
                        arm: false,
                    });
                }
            }
            ExprData::Match { subject, arms, .. } => {
                for &arm in hir.match_arm_list(*arms) {
                    for &value in hir.expr_list(hir.match_arm(arm).conditions) {
                        if let Some((held, literal)) = self.never_the_literal(hir, *subject, value)
                        {
                            out.push(ImpossibleComparison {
                                range: hir.expr(value).range(),
                                held,
                                literal,
                                always: false,
                                arm: true,
                            });
                        }
                    }
                }
            }
            _ => {}
        });
        out
    }

    /// The subject rendered and the literal written, where `literal` is a string or int literal and
    /// every alternative of `subject` at `literal` is a value none of which it is.
    fn never_the_literal(
        &self,
        hir: &FileHir,
        subject: ExprId,
        literal: ExprId,
    ) -> Option<(String, String)> {
        let value = self.literal_value(hir, literal)?;
        // Two values the author wrote side by side are a comparison nobody inferred anything for:
        // `3000000000 === 2147483647` asks which platform this is, and `when(1 === 0, ...)` in a
        // test is the false it means to pass. What this check is for is a value the *flow*
        // settled, which the author cannot see by reading the line.
        if self.literal_value(hir, subject).is_some() {
            return None;
        }
        let path = phrost_body::value_path_of(hir, subject)?;
        // Read where the literal is: for a `match` arm, what the arms above it left.
        let at = hir.expr(literal).range().start();
        let held = self.resolve_path(at, hir, &path, FOLLOW_LIMIT)?;
        let operands = match self.union_operands(at, hir, &held) {
            Some(operands) => operands.into_iter().map(|operand| operand.held).collect(),
            None => vec![held.clone()],
        };
        let mut listed: Vec<LiteralTy> = Vec::new();
        for operand in &operands {
            listed.push(self.literal_of_held(hir, operand)?);
        }
        if listed.is_empty() || listed.iter().any(|it| value.fits(it)) {
            return None;
        }
        let rendered = self.render_held(at, hir, &held, crate::variables::Naming::Short)?;
        Some((rendered, Spelled::render(value)))
    }
}
