//! `sensitive-parameter` and the parameter that holds an object.
//!
//! The rule decides by the parameter's *name*: one ending in `token`, `secret` or `password` is
//! told to carry `#[\SensitiveParameter]`. What the attribute does is keep the argument's value out
//! of a stack trace, and PHP's trace prints an object as its class and nothing else:
//!
//! ```text
//! #0 sp.php(4): f(Object(Token), 'hunter2', Array)
//! ```
//!
//! Run on PHP 8.5 with `zend.exception_ignore_args=0`, the one setting under which a trace carries
//! arguments at all. The string is there to read and the object is a class name. So a parameter
//! whose declared type admits only objects has nothing the attribute keeps out, and the name that
//! made the rule speak is about the class: Drupal's `Token` service, which substitutes
//! `[node:title]` into text, injected as `Token $token` into seven widgets of one real project, and
//! Symfony's `TokenInterface $token`, six of fourteen findings read on four frameworks.
//!
//! A type that admits a scalar or an array -- `string`, `int`, `mixed`, `iterable`, `callable`
//! (which a string can be), no type at all, `Token|string` -- stays reported: that is the value the
//! attribute is for. An array prints as `Array` in PHP's own trace too, and stays reported anyway,
//! because an array of credentials is data and an error reporter that serialises a frame's
//! arguments prints it whole. What this gives up is the same reporter walking an *object's*
//! properties: a value object holding a secret is reported no longer, and keeping it out of such a
//! reporter is the class's own business (`__debugInfo`, or the attribute on its constructor).

use mago_span::{HasSpan, Span};
use mago_syntax::cst::{Hint, Node, Program};

use super::descent::Descent;

/// A parameter whose declared type admits only objects.
pub(super) struct ObjectParameter;

impl ObjectParameter {
    /// Whether the parameter whose variable is at `variable` is declared to hold only objects.
    ///
    /// `variable` is the finding's primary annotation, which the rule puts on the parameter's
    /// variable. A parameter this cannot find again is not one it has judged, so the answer is no
    /// and the finding stands.
    pub(super) fn is_at(program: &Program<'_>, variable: Span) -> bool {
        Descent::to(program, variable, |node| match node {
            Node::FunctionLikeParameter(parameter) if parameter.variable.span() == variable => {
                Some(
                    parameter
                        .hint
                        .as_ref()
                        .is_some_and(Self::admits_only_objects),
                )
            }
            _ => None,
        })
        .unwrap_or(false)
    }

    /// Every arm named, so that a hint mago adds later is a compile error here rather than an
    /// answer nobody chose.
    fn admits_only_objects(hint: &Hint<'_>) -> bool {
        Self::holds(hint) == Holds::Objects
    }

    /// What a hint lets a trace print, decided over the whole type rather than per operand: mago
    /// builds a union to the right, so `Token|null|false` is `Token|(null|false)`, and an operand
    /// can itself be a union of nothing but `null` and `false`.
    fn holds(hint: &Hint<'_>) -> Holds {
        match hint {
            Hint::Identifier(_)
            | Hint::Object(_)
            | Hint::Static(_)
            | Hint::Self_(_)
            | Hint::Parent(_) => Holds::Objects,
            // `?Token` and `Token|null` print `NULL` when they hold nothing, which is no secret.
            Hint::Null(_) | Hint::False(_) => Holds::Nothing,
            Hint::Nullable(nullable) => Self::holds(nullable.hint),
            Hint::Parenthesized(parenthesized) => Self::holds(parenthesized.hint),
            Hint::Union(union) => Self::holds(union.left).or(Self::holds(union.right)),
            // An intersection is of classes and interfaces, and each operand says so.
            Hint::Intersection(intersection) => {
                if Self::holds(intersection.left) == Holds::Objects
                    && Self::holds(intersection.right) == Holds::Objects
                {
                    Holds::Objects
                } else {
                    Holds::Values
                }
            }
            Hint::True(_)
            | Hint::Array(_)
            | Hint::Callable(_)
            | Hint::Void(_)
            | Hint::Never(_)
            | Hint::Float(_)
            | Hint::Bool(_)
            | Hint::Integer(_)
            | Hint::String(_)
            | Hint::Mixed(_)
            | Hint::Iterable(_) => Holds::Values,
        }
    }
}

/// What a parameter's type lets a stack trace print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    /// Only `null` or `false`: no value at all.
    Nothing,
    /// An object, printed as its class -- or nothing.
    Objects,
    /// Something a trace prints as it is, or that a reporter serialises whole.
    Values,
}

impl Holds {
    /// Both operands of a union: a value anywhere is a value, and otherwise an object anywhere.
    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Values, _) | (_, Self::Values) => Self::Values,
            (Self::Objects, _) | (_, Self::Objects) => Self::Objects,
            (Self::Nothing, Self::Nothing) => Self::Nothing,
        }
    }
}
