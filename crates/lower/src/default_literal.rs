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

    /// The value `value` is, where it is one a docblock type can name: a string, or an int with
    /// its sign. `None` for anything else, a float included -- no docblock lists one.
    pub(crate) fn value_literal(
        &mut self,
        value: &mago_syntax::cst::Expression<'_>,
    ) -> Option<phrost_model::LiteralTy> {
        use mago_syntax::cst::{Expression, Literal, UnaryPrefixOperator};
        use phrost_model::LiteralTy;

        match value {
            Expression::Literal(Literal::String(string)) => Some(LiteralTy::String(
                self.interner.name(std::str::from_utf8(string.value?).ok()?),
            )),
            Expression::Literal(Literal::Integer(int)) => {
                Some(LiteralTy::Int(i64::try_from(int.value?).ok()?))
            }
            Expression::Parenthesized(inner) => self.value_literal(inner.expression),
            Expression::UnaryPrefix(unary) => {
                let negated = match unary.operator {
                    UnaryPrefixOperator::Negation(_) => true,
                    UnaryPrefixOperator::Plus(_) => false,
                    _ => return None,
                };
                match self.value_literal(unary.operand)? {
                    LiteralTy::Int(value) if negated => Some(LiteralTy::Int(-value)),
                    int @ LiteralTy::Int(_) => Some(int),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
