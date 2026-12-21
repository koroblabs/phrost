//! `no-empty-catch-clause` and the empty `catch` that says why it is empty.
//!
//! The rule reports a `catch` whose block holds no statement, and mago counts only statements: a
//! comment is trivia, so
//!
//! ```php
//! catch (IntegrityConstraintViolationException) {
//!   // A concurrent or earlier call pinned it first; that pin stands.
//! }
//! ```
//!
//! is reported exactly like `catch (Exception $e) {}`. The two are different code. The rule exists
//! because swallowing an exception *silently* hides a failure nobody decided to ignore; a comment
//! inside the block is the decision, written down where the next reader looks for it. The only
//! other ways to quiet the finding were a log line nobody wants in a branch that is the expected
//! path, or switching the rule off for the whole project -- which also loses the `{}` that really
//! is an accident.
//!
//! ESLint's `no-empty` draws the line in the same place: a block holding a comment is not empty.
//!
//! Any comment counts, of any spelling, as long as it is inside the braces. One before the
//! `catch` or after the block is about something else as far as the tree can tell, and a comment
//! inside the parentheses (`catch (/* x */ E $e)`) is not an explanation of the body.

use mago_span::Span;
use mago_syntax::cst::{Node, Program};

use super::descent::Descent;

/// An empty `catch` whose author said why it is empty.
pub(super) struct ExplainedCatch;

impl ExplainedCatch {
    /// Whether the `catch` clause at `clause` holds a comment inside its braces.
    ///
    /// `clause` is the finding's primary annotation, which the rule puts on the whole clause. A
    /// clause this cannot find again is not one it has judged, so the answer is no and the finding
    /// stands.
    pub(super) fn is_explained_at(program: &Program<'_>, clause: Span) -> bool {
        let Some(block) = Descent::to(program, clause, |node| match node {
            Node::TryCatchClause(catch) if mago_span::HasSpan::span(catch) == clause => {
                Some((catch.block.left_brace, catch.block.right_brace))
            }
            _ => None,
        }) else {
            return false;
        };
        let (left, right) = block;

        // Trivia are in source order, so the search could stop early; it does not need to. This
        // runs only on a finding, and an empty `catch` is a handful per project.
        program.trivia.iter().any(|trivia| {
            trivia.kind.is_comment()
                && left.end.offset <= trivia.span.start.offset
                && trivia.span.end.offset <= right.start.offset
        })
    }
}
