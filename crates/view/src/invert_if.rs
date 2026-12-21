//! An `if` turned round: the opposite condition, and its branches the other way about.
//!
//! Which `if` has another branch to change places with is [`phrost_body::invertible_at`], and how a
//! condition reads backwards is [`crate::negated`]. What is left is the text: where the brackets and
//! braces are, which the tree has no record of.

use phrost_body::InsteadOfElse;
use phrost_model::{TextRange, TextSize};

use crate::{detached_code::Code, negated::Negation, view::IndexView};

/// The rewrite of one `if`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InvertedIf {
    pub range: TextRange,
    pub text: String,
}

impl IndexView<'_> {
    /// The `if` whose condition is around `at`, inverted.
    ///
    /// The condition or the keyword and not the branches: a cursor in one is about the code there.
    pub fn inverted_if_at(&self, at: TextRange) -> Option<InvertedIf> {
        if self.is_template() {
            return None;
        }
        let open = self.current()?;
        let (hir, text) = (open.hir(), open.text());
        let found = phrost_body::invertible_at(hir, at)?;
        let code = Code { hir, text };
        if code.slice(found.range).contains("?>") {
            return None;
        }

        let start = usize::from(found.range.start());
        let keyword = ["elseif", "if"]
            .into_iter()
            .find(|word| Self::begins_with(text, start, word))?;
        let opens = code.next(start + keyword.len(), '(')?;
        let condition = usize::from(hir.expr(found.condition).range().end());
        // The last `)` in front of the brace is the `if`'s own.
        let (mut closes, mut brace) = (None, code.past_blank(condition));
        while text.get(brace..)?.starts_with(')') {
            closes = Some(brace);
            brace = code.past_blank(brace + 1);
        }
        let closes = closes?;
        if !text.get(brace..)?.starts_with('{') || usize::from(at.end()) > brace {
            return None;
        }
        let condition = Negation::of(self, hir, text, found.condition, (opens + 1, closes))?;
        let head = format!(
            "{}{condition}{}",
            text.get(start..=opens)?,
            text.get(closes..=brace)?
        );

        let then_closes = code.brace_after(brace, found.then_ends)?;
        let then = text.get(brace + 1..then_closes)?;
        let after = code.past_blank(then_closes + 1);
        if after < usize::from(found.range.end()) {
            // There is an `else`, and one with a condition of its own is a branch of a chain.
            if !Self::begins_with(text, after, "else") {
                return None;
            }
            let else_opens = code.next(after + "else".len(), '{')?;
            let else_closes = code.brace_after(else_opens, found.else_ends)?;
            if else_closes + 1 != usize::from(found.range.end()) {
                return None;
            }
            return Some(InvertedIf {
                range: found.range,
                text: format!(
                    "{head}{}{}{then}}}",
                    text.get(else_opens + 1..else_closes)?,
                    text.get(then_closes..=else_opens)?,
                ),
            });
        }

        // With no `else`, what is after the `if` becomes what is inside it. One that is itself the
        // branch of another has nothing after it to speak of.
        if keyword == "elseif" || Self::ends_with_else(&text[..start]) || then.trim().is_empty() {
            return None;
        }
        let indent = self.indentation_at(found.range.start());
        let first = brace + 1 + (then.len() - then.trim_start().len());
        let depth = self.indentation_at(TextSize::try_from(first).ok()?);
        let step = depth
            .strip_prefix(&indent)
            .filter(|step| !step.is_empty())
            .map(str::to_owned)
            .or_else(|| self.indent_step())
            .unwrap_or_else(|| "    ".to_owned());
        let inside = format!("{indent}{step}");
        let mut end = found.range.end();
        // Markup after the `if` is output, and it would be left out with the branch.
        let ends_there = |until: TextSize| {
            !code
                .slice(TextRange::new(end, until.max(end)))
                .contains("?>")
        };
        let leave = match found.otherwise? {
            InsteadOfElse::Returns(until) => ends_there(until).then(|| "return;".to_owned())?,
            InsteadOfElse::Continues(until) => ends_there(until).then(|| "continue;".to_owned())?,
            InsteadOfElse::Leaves(statement) => {
                let between = TextRange::new(end, statement.start());
                if !code.slice(between).trim().is_empty() {
                    return None;
                }
                end = statement.end();
                code.at_depth(statement, &indent, &inside)
            }
        };
        let then = TextRange::new(
            TextSize::try_from(first).ok()?,
            TextSize::try_from(brace + 1 + then.trim_end().len()).ok()?,
        );
        let line = match text.contains("\r\n") {
            true => "\r\n",
            false => "\n",
        };
        Some(InvertedIf {
            range: TextRange::new(found.range.start(), end),
            text: format!(
                "{head}{line}{inside}{leave}{line}{indent}}}{line}{line}{indent}{}",
                code.at_depth(then, &depth, &indent)
            ),
        })
    }

    /// Whether the word at `at` is `word`, and all of it.
    fn begins_with(text: &str, at: usize, word: &str) -> bool {
        text.get(at..at + word.len())
            .is_some_and(|found| found.eq_ignore_ascii_case(word))
            && !text[at + word.len()..]
                .starts_with(|next: char| next.is_ascii_alphanumeric() || next == '_')
    }

    fn ends_with_else(before: &str) -> bool {
        let before = before.trim_end();
        before
            .len()
            .checked_sub("else".len())
            .is_some_and(|at| Self::begins_with(before, at, "else"))
    }
}
