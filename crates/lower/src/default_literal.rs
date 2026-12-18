//! What kind of literal a declaration's default is -- see [`phrost_hir::DefaultLiteral`].

use crate::lowerer::Lowerer;

impl Lowerer<'_, '_> {
    /// What kind of literal `value` is, for a default or a constant's value; `None` for anything
    /// PHP evaluates later. See [`phrost_hir::DefaultLiteral`].
    pub(crate) fn default_literal(
        value: &mago_syntax::cst::Expression<'_>,
    ) -> Option<phrost_hir::DefaultLiteral> {
        use mago_syntax::cst::{Expression, Literal, UnaryPrefixOperator};
        use phrost_hir::DefaultLiteral;

        Some(match value {
            Expression::Literal(literal) => match literal {
                Literal::String(_) => DefaultLiteral::String,
                Literal::Integer(_) => DefaultLiteral::Int,
                Literal::Float(_) => DefaultLiteral::Float,
                Literal::True(_) => DefaultLiteral::True,
                Literal::False(_) => DefaultLiteral::False,
                Literal::Null(_) => DefaultLiteral::Null,
            },
            Expression::Array(_) | Expression::LegacyArray(_) => DefaultLiteral::Array,
            Expression::Parenthesized(inner) => return Self::default_literal(inner.expression),
            // `-1` and `+1.5`: a sign keeps the number what it was.
            Expression::UnaryPrefix(unary)
                if matches!(
                    unary.operator,
                    UnaryPrefixOperator::Negation(_) | UnaryPrefixOperator::Plus(_)
                ) =>
            {
                match Self::default_literal(unary.operand)? {
                    number @ (DefaultLiteral::Int | DefaultLiteral::Float) => number,
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
}
