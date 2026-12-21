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
//! names none, which PHPStan and Psalm both read as being about the assignment below. The name is
//! the `$word` after the type, read past brackets, so a `$` inside the type -- `callable(Row $row):
//! bool`, `Closure(int $id): void`, `($x is int ? A : B)` -- names nothing; the `@var $x Type` order
//! is read too. The type may run over several lines of the docblock.
//!
//! The docblock is the last `/** */` before the assignment with nothing but space and other
//! comments between, which is the one PHP-Parser's `getDocComment()` hands PHPStan: a `//` line
//! between the two does not detach it. A `//` or `/* */` comment is never read as a docblock.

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
        let Some(docblock) = Self::docblock_before(program, text, start) else {
            return false;
        };
        Self::types(&Self::body(docblock), variable)
    }

    /// The last docblock before `start`, past space and other comments only.
    fn docblock_before<'text>(
        program: &Program<'_>,
        text: &'text str,
        start: usize,
    ) -> Option<&'text str> {
        let mut comments = program
            .trivia
            .iter()
            .filter(|trivia| trivia.kind.is_comment() && trivia.span.end.offset as usize <= start)
            .map(|trivia| {
                (
                    trivia.span.start.offset as usize,
                    trivia.span.end.offset as usize,
                )
            })
            .collect::<Vec<_>>();
        comments.sort_unstable();
        let mut cursor = start;
        for (from, to) in comments.into_iter().rev() {
            if !text.get(to..cursor)?.trim().is_empty() {
                return None;
            }
            let comment = text.get(from..to)?;
            if comment.starts_with("/**") {
                return Some(comment);
            }
            cursor = from;
        }
        None
    }

    /// A docblock's text without its delimiters and the `*` each line opens with.
    fn body(docblock: &str) -> String {
        let inner = docblock
            .strip_prefix("/**")
            .unwrap_or(docblock)
            .strip_suffix("*/")
            .unwrap_or(docblock);
        inner
            .lines()
            .map(|line| {
                let line = line.trim_start();
                line.strip_prefix('*').unwrap_or(line)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The `$name` a text starts with.
    fn variable_at(text: &str) -> Option<&str> {
        let rest = text.strip_prefix('$')?;
        let length = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        (length > 0).then(|| &text[..=length])
    }

    /// Whether a tag in `body` types `variable`: one that names it, or one that names nothing.
    fn types(body: &str, variable: &str) -> bool {
        VAR_TAGS.iter().any(|tag| {
            body.match_indices(tag).any(|(at, _)| {
                let after = &body[at + tag.len()..];
                // `@var` and not `@variant`.
                if !after.starts_with(char::is_whitespace) {
                    return false;
                }
                match Self::named(after.trim_start()) {
                    Some(named) => named == variable,
                    None => true,
                }
            })
        })
    }

    /// The variable a tag's text names: `$x` first, or the `$word` after the type.
    fn named(tag: &str) -> Option<&str> {
        if let Some(name) = Self::variable_at(tag) {
            return Some(name);
        }
        let rest = &tag[Self::type_length(tag)..];
        // Only space on the tag's own line: a description below is not a name.
        let rest = rest.trim_start_matches([' ', '\t']);
        Self::variable_at(rest)
    }

    /// How far a type runs from the start of `tag`: past brackets, and past a space that a `:`,
    /// `|` or `&` joins across (`callable(int): bool`, `int | string`).
    fn type_length(tag: &str) -> usize {
        let mut depth = 0usize;
        let mut joined = false;
        for (at, c) in tag.char_indices() {
            match c {
                '<' | '{' | '(' | '[' => depth += 1,
                '>' | '}' | ')' | ']' => depth = depth.saturating_sub(1),
                c if c.is_whitespace() && depth == 0 => {
                    let next = tag[at..].trim_start().chars().next();
                    if !(joined || matches!(next, Some(':' | '|' | '&'))) {
                        return at;
                    }
                }
                _ => {}
            }
            if !c.is_whitespace() {
                joined = matches!(c, ':' | '|' | '&');
            }
        }
        tag.len()
    }
}
