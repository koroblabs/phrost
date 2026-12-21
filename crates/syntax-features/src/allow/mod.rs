//! `// phrost: allow no-eval -- runs the code an administrator pastes on /devel/php`: one finding
//! marked as deliberate, where it is.
//!
//! `lint.off` is the answer when a project disagrees with a rule. This is the answer when it agrees
//! with the rule and one site is the exception -- the form whose whole purpose is to run pasted
//! code, in a project that wants every *other* `eval` to fail the gate. Switching the rule off for
//! that file would hide the next `eval` written there too.
//!
//! # The rules of the marker
//!
//! - **It names its codes**, one by one, and there is no `all`: a marker that silenced everything
//!   would silence the finding nobody has read yet. Any code phrost reports works, a check's or a
//!   lint rule's.
//! - **It says why**, after `--`. A marker with no reason allows nothing and is itself reported
//!   (`allow-without-reason`), because the reason is the part the next reader needs -- the same
//!   bargain an empty `catch` makes with `no-empty-catch-clause`.
//! - **It covers the statement below it** and nothing else: the next statement or class member,
//!   with only whitespace and comments between. A marker above a method covers the method's body,
//!   which is what a reader standing at that marker sees as "below" -- and the docblock between
//!   the two, whose findings are about the same declaration.
//! - **A marker that allows nothing is reported** (`unused-allow`), so one left behind after the
//!   code it excused was rewritten surfaces instead of waiting for a new finding to swallow. That
//!   includes a code the project has switched off -- a marker under a rule that no longer runs
//!   is the stale one -- and a misspelt code, which is how a typo in a marker is caught at all.
//!
//! # Cost
//!
//! Nothing for a file that holds no marker: [`Allowances::read`] asks the text for the marker's
//! words before parsing anything, and the files that hold one are the handful a project chose.
//!
//! mago's own `@mago-expect` and `@mago-ignore` still reach its rules, because its linter reads
//! them inside the call phrost makes and offers no switch -- see `lint::MAGO_SUPPRESSION_ADVICE`.
//! They cover the lint rules only, an unfulfilled one says nothing, and inside a body one reaches
//! past its own statement; this marker is the one that reaches every check, covers one statement
//! and reports itself when stale.

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_span::HasSpan;
use mago_syntax::cst::{Node, Program, Statement};
use phrost_model::{TextRange, TextSize};
use phrost_syntax::text_range;
use std::borrow::Cow;

use crate::lint::{LintCategory, LintIssue, LintSeverity};

/// A marker whose reason is missing.
pub const WITHOUT_REASON: &str = "allow-without-reason";
/// A marker that allowed nothing.
pub const UNUSED: &str = "unused-allow";

/// The words that make a comment a marker.
const MARKER: &str = "phrost: allow";

/// Every marker in one file, and which of their codes a finding has used.
#[derive(Debug, Default)]
pub struct Allowances {
    markers: Vec<Marker>,
}

#[derive(Debug)]
struct Marker {
    /// The comment, which is where a report about the marker itself goes.
    at: TextRange,
    /// The codes it names, each with whether a finding was allowed under it.
    codes: Vec<(String, bool)>,
    said_why: bool,
    /// The statement below and the comments before it, or `None` when nothing follows the marker.
    covers: Option<TextRange>,
}

impl Allowances {
    /// The markers `text` holds; empty, without a parse, when it holds none.
    pub fn read(text: &str) -> Self {
        if !text.contains(MARKER) {
            return Self::default();
        }
        let arena = LocalArena::new();
        let file = File::ephemeral(
            Cow::Borrowed("allowances".as_bytes()),
            Cow::Owned(text.as_bytes().to_vec()),
        );
        let program = mago_syntax::parser::parse_file(&arena, &file);
        Self::of(program, text)
    }

    fn of(program: &Program<'_>, text: &str) -> Self {
        // Every comment stands between a marker and its statement without breaking the two apart
        // -- a member's docblock most of all, since a member's span starts at its modifiers -- but
        // only a comment that is not a docblock can be a marker.
        let comments = program
            .trivia
            .iter()
            .filter(|trivia| trivia.kind.is_comment())
            .map(|trivia| text_range(trivia.span))
            .collect::<Vec<_>>();
        let found = program
            .trivia
            .iter()
            .filter(|trivia| trivia.kind.is_comment() && !trivia.kind.is_docblock())
            .map(|trivia| text_range(trivia.span))
            .filter_map(|at| {
                Some((
                    at,
                    Said::of(text.get(usize::from(at.start())..usize::from(at.end()))?)?,
                ))
            })
            .collect::<Vec<_>>();
        if found.is_empty() {
            return Self::default();
        }

        let statements = Self::statements(program);
        let markers = found
            .into_iter()
            .map(|(at, said)| Marker {
                at,
                codes: said.codes.into_iter().map(|code| (code, false)).collect(),
                said_why: said.said_why,
                covers: Self::statement_below(at, &statements, &comments, text),
            })
            .collect();
        Self { markers }
    }

    /// Every statement and class member, by where it starts and then outermost first.
    fn statements(program: &Program<'_>) -> Vec<TextRange> {
        let mut found = Vec::new();
        // An explicit worklist rather than recursion, for the reason `lint`'s walks give.
        let mut pending = vec![Node::Program(program)];
        while let Some(node) = pending.pop() {
            if matches!(node, Node::Statement(_) | Node::ClassLikeMember(_)) {
                found.push(text_range(node.span()));
            }
            node.visit_children(|child| pending.push(child));
        }
        found.sort_by_key(|range| (range.start(), std::cmp::Reverse(range.end())));
        found
    }

    /// The first statement starting after the marker, when only whitespace and comments stand
    /// between the two.
    fn statement_below(
        at: TextRange,
        statements: &[TextRange],
        comments: &[TextRange],
        text: &str,
    ) -> Option<TextRange> {
        let first = statements.partition_point(|range| range.start() < at.end());
        let statement = *statements.get(first)?;
        let mut from = at.end();
        for comment in comments
            .iter()
            .filter(|comment| comment.start() >= at.end() && comment.end() <= statement.start())
        {
            if !Self::blank(text, from, comment.start()) {
                return None;
            }
            from = comment.end();
        }
        Self::blank(text, from, statement.start())
            .then(|| TextRange::new(at.end(), statement.end()))
    }

    fn blank(text: &str, from: TextSize, to: TextSize) -> bool {
        text.get(usize::from(from)..usize::from(to))
            .is_some_and(|between| between.trim().is_empty())
    }

    /// Whether a finding of `code` at `range` is one a marker allows; the marker remembers it was
    /// used, which is what [`Self::findings`] reads.
    pub fn allows(&mut self, code: &str, range: TextRange) -> bool {
        let mut allowed = false;
        for marker in &mut self.markers {
            let Some(covers) = marker.covers else {
                continue;
            };
            if !marker.said_why || !covers.contains(range.start()) {
                continue;
            }
            for (named, used) in &mut marker.codes {
                if named == code {
                    *used = true;
                    allowed = true;
                }
            }
        }
        allowed
    }

    /// Whether a marker allows a finding of `code` at `range`, without counting it as used: for a
    /// question about a finding rather than the report of one.
    pub fn covers(&self, code: &str, range: TextRange) -> bool {
        self.markers.iter().any(|marker| {
            marker.said_why
                && marker
                    .covers
                    .is_some_and(|covers| covers.contains(range.start()))
                && marker.codes.iter().any(|(named, _)| named == code)
        })
    }

    /// What is wrong with the markers themselves, once every finding has been offered to
    /// [`Self::allows`]: a reason missing, or a code that allowed nothing. Not under a code in
    /// `off`.
    pub fn findings(&self, off: &[String]) -> Vec<LintIssue> {
        let wanted = |code: &str| !off.iter().any(|switched| switched == code);
        let mut found = Vec::new();
        for marker in &self.markers {
            if !marker.said_why {
                if wanted(WITHOUT_REASON) {
                    found.push(Self::issue(
                        marker.at,
                        WITHOUT_REASON,
                        "This marker does not say why the finding is deliberate, so it allows \
                         nothing."
                            .to_owned(),
                        "Write the reason after `--`, as in `// phrost: allow no-eval -- runs the \
                         code an administrator pastes`.",
                    ));
                }
                continue;
            }
            if !wanted(UNUSED) {
                continue;
            }
            if marker.codes.is_empty() {
                found.push(Self::issue(
                    marker.at,
                    UNUSED,
                    "This marker names no code, so it allows nothing.".to_owned(),
                    "Name the code of the finding it is for, before `--`.",
                ));
                continue;
            }
            if marker.covers.is_none() {
                found.push(Self::issue(
                    marker.at,
                    UNUSED,
                    "Nothing follows this marker for it to allow.".to_owned(),
                    "A marker covers the statement directly below it.",
                ));
                continue;
            }
            for (code, _) in marker.codes.iter().filter(|(_, used)| !used) {
                let (message, help) = match code.as_str() {
                    "all" | "*" => (
                        format!("`{code}` is not a code: a marker names each code it allows."),
                        "Name the code of the finding it is for.",
                    ),
                    _ => (
                        format!(
                            "Nothing in the statement below reports `{code}`, so this marker \
                             allows nothing there."
                        ),
                        "Remove the code from the marker -- the finding it excused is gone, or the \
                         code is misspelt or switched off.",
                    ),
                };
                found.push(Self::issue(marker.at, UNUSED, message, help));
            }
        }
        found
    }

    fn issue(at: TextRange, code: &str, message: String, help: &str) -> LintIssue {
        LintIssue {
            range: at,
            code: code.to_owned(),
            message,
            severity: LintSeverity::Warning,
            help: Some(help.to_owned()),
            category: LintCategory::Maintainability,
        }
    }
}

/// A marker line to write: where it goes, and the whole line with its indentation and newline.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MarkerLine {
    pub at: TextSize,
    pub text: String,
}

impl MarkerLine {
    /// The line that would allow the finding of `code` at `range`, its reason left to be written.
    ///
    /// Above the innermost statement holding the finding, because a marker covers all of the
    /// statement below it and a wider one would swallow findings nobody has read. `None` where no
    /// line of its own can stand above that statement -- one in markup, or a file that does not
    /// say.
    pub fn over(text: &str, code: &str, range: TextRange) -> Option<Self> {
        let arena = LocalArena::new();
        let file = File::ephemeral(
            Cow::Borrowed("allowances".as_bytes()),
            Cow::Owned(text.as_bytes().to_vec()),
        );
        let program = mago_syntax::parser::parse_file(&arena, &file);

        let docblocks = program
            .trivia
            .iter()
            .filter(|trivia| trivia.kind.is_docblock())
            .map(|trivia| text_range(trivia.span))
            .collect::<Vec<_>>();
        // A statement as written in the file: from its docblock, where one stands right above it.
        let documented = |statement: TextRange| {
            docblocks
                .iter()
                .rev()
                .find(|docblock| docblock.end() <= statement.start())
                .filter(|docblock| Allowances::blank(text, docblock.end(), statement.start()))
                .map_or(statement, |docblock| {
                    TextRange::new(docblock.start(), statement.end())
                })
        };
        let markup = Self::markup(program);
        let place = Allowances::statements(program)
            .into_iter()
            .map(documented)
            .filter(|statement| statement.contains(range.start()))
            .filter_map(|statement| {
                let line = Self::line_of(text, statement.start())?;
                let outside = |held: &TextRange| !(held.start() <= line && line < held.end());
                markup
                    .iter()
                    .all(outside)
                    .then_some((statement.len(), line, statement.start()))
            })
            // Innermost, by being shortest.
            .min_by_key(|(length, ..)| *length);
        let (_, at, first) = place?;
        let indent = text.get(usize::from(at)..usize::from(first))?;
        let newline = match text.contains("\r\n") {
            true => "\r\n",
            false => "\n",
        };
        Some(Self {
            at,
            text: format!("{indent}// {MARKER} {code} -- {newline}"),
        })
    }

    /// Where the line `offset` stands on starts, when nothing but indentation is before it.
    fn line_of(text: &str, offset: TextSize) -> Option<TextSize> {
        let before = text.get(..usize::from(offset))?;
        let start = before.rfind('\n').map_or(0, |at| at + 1);
        before[start..]
            .trim()
            .is_empty()
            .then(|| TextSize::try_from(start).expect("an offset before one that fits also fits"))
    }

    /// Everything a PHP comment cannot be written in: text outside the tags, and the tags.
    fn markup(program: &Program<'_>) -> Vec<TextRange> {
        let mut found = Vec::new();
        let mut pending = vec![Node::Program(program)];
        while let Some(node) = pending.pop() {
            if matches!(
                node,
                Node::Statement(
                    Statement::Inline(_)
                        | Statement::OpeningTag(_)
                        | Statement::ClosingTag(_)
                        | Statement::EchoTag(_)
                )
            ) {
                found.push(text_range(node.span()));
            }
            node.visit_children(|child| pending.push(child));
        }
        found
    }
}

/// What one comment says, when it is a marker.
#[derive(Debug, PartialEq, Eq)]
struct Said {
    codes: Vec<String>,
    said_why: bool,
}

impl Said {
    /// `// phrost: allow a, b -- why`, `# phrost: allow a -- why`, `/* phrost: allow a -- why */`.
    fn of(comment: &str) -> Option<Self> {
        let body = comment
            .strip_prefix("//")
            .or_else(|| comment.strip_prefix('#'))
            .or_else(|| {
                comment
                    .strip_prefix("/*")
                    .map(|body| body.strip_suffix("*/").unwrap_or(body))
            })?;
        let rest = body
            .trim_start()
            .strip_prefix("phrost:")?
            .trim_start()
            .strip_prefix("allow")?;
        // `allowed`, `allowance`: another word, not the marker.
        if rest
            .chars()
            .next()
            .is_some_and(|next| !next.is_whitespace())
        {
            return None;
        }
        let (codes, why) = rest.split_once("--").unwrap_or((rest, ""));
        Some(Self {
            codes: codes
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|code| !code.is_empty())
                .map(str::to_owned)
                .collect(),
            said_why: !why.trim().is_empty(),
        })
    }
}

#[cfg(test)]
mod tests;
