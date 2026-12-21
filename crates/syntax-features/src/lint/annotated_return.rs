//! `inline-variable-return` and the variable that exists to carry a `@var`.
//!
//! The rule reports an assignment followed at once by a `return` of the same variable, and offers
//! to fold the two into `return <expression>;`. Where the assignment carries a docblock naming the
//! variable's type,
//!
//! ```php
//! /** @var list<array{code: string, label: string}> $rows */
//! $rows = $this->connection->select('reason')->fetchAll();
//! return $rows;
//! ```
//!
//! the variable is the only place PHP lets that type be written: a `return` statement takes no
//! `@var`, so folding it in hands the caller whatever the expression was typed as (`array` here)
//! and loses what the line said. Ten of eleven findings on one real project were this shape, every
//! one the narrowed type PHPStan checks the method's `@return` against.
//!
//! A tag counts when it is `@var`, `@phpstan-var` or `@psalm-var` and either names this variable or
//! names none, which PHPStan and Psalm both read as being about the assignment below. The docblock
//! has to be the last thing before the assignment, with nothing but space between; a comment that
//! is not a docblock (`//`, `/* */`) is not read by either tool and so does not count.

use mago_span::Span;
use mago_syntax::cst::Program;

/// An assignment whose docblock types the variable it writes.
pub(super) struct AnnotatedReturn;

/// The tags that type a variable, as PHPStan and Psalm read them.
const VAR_TAGS: &[&str] = &["@var", "@phpstan-var", "@psalm-var"];

impl AnnotatedReturn {
    /// Whether the assignment statement at `statement` is typed by the docblock just above it.
    ///
    /// `statement` is the finding's primary annotation, which the rule puts on the assignment's
    /// statement, so it starts at the variable written.
    pub(super) fn is_at(program: &Program<'_>, text: &str, statement: Span) -> bool {
        let start = statement.start.offset as usize;
        let Some(variable) = Self::variable_at(text.get(start..).unwrap_or_default()) else {
            return false;
        };
        // The comment ending last before the statement, and only if nothing but space is between.
        let Some(docblock) = program
            .trivia
            .iter()
            .filter(|trivia| trivia.kind.is_comment() && trivia.span.end.offset as usize <= start)
            .max_by_key(|trivia| trivia.span.end.offset)
            .and_then(|trivia| {
                let (from, to) = (
                    trivia.span.start.offset as usize,
                    trivia.span.end.offset as usize,
                );
                let between = text.get(to..start)?;
                let comment = text.get(from..to)?;
                (between.trim().is_empty() && comment.starts_with("/**")).then_some(comment)
            })
        else {
            return false;
        };
        Self::types(docblock, variable)
    }

    /// The `$name` a statement starts with.
    fn variable_at(text: &str) -> Option<&str> {
        let rest = text.strip_prefix('$')?;
        let length = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        (length > 0).then(|| &text[..=length])
    }

    /// Whether a tag in `docblock` types `variable`: one that names it, or one that names nothing.
    fn types(docblock: &str, variable: &str) -> bool {
        docblock.lines().any(|line| {
            VAR_TAGS.iter().any(|tag| {
                line.match_indices(tag).any(|(at, _)| {
                    let after = &line[at + tag.len()..];
                    // `@var` and not `@variant`.
                    if !after.starts_with(char::is_whitespace) {
                        return false;
                    }
                    match Self::variable_at(&after[after.find('$').unwrap_or(after.len())..]) {
                        Some(named) => named == variable,
                        None => true,
                    }
                })
            })
        })
    }
}
