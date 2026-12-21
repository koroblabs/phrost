//! Writing the arms a `match` over an enum leaves out -- the repair for `unhandled-case`.
//!
//! One arm per missing case, after the last one written. An arm has to have a value, and none is
//! known, so it throws: what the `match` did for that case before, with a message that says which
//! case it was. A `match` with a `default` is never reported, so there is none to stay ahead of.
//!
//! Not preferred and not [`super::Offer::unattended`]: the other repair is a `default`, and what a
//! case should do is for a person to write.

use phrost_model::{TextRange, TextSize};
use phrost_view::{ImportKind, NameAnchor, UnhandledCases};

use super::{
    ActionKind, ActionSubject, CodeAction, Offer, SubjectSites, TextEdit,
    add_method::AddMissingMethod,
};
use crate::diagnostics::matches::UNHANDLED_CASE;

pub(super) struct AddMissingArms;

impl Offer for AddMissingArms {
    fn kind(&self) -> ActionKind {
        ActionKind::QuickFix
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::Expression
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        let at = sites.at();
        // The innermost reported `match` the range is in, and not through a `match` or a closure
        // written inside one of its arms.
        let Some(found) = view
            .unhandled_cases()
            .into_iter()
            .filter(|found| found.whole.start() <= at.start() && at.end() <= found.whole.end())
            .min_by_key(|found| found.whole.len())
            .filter(|found| {
                !found
                    .nested
                    .iter()
                    .any(|inner| inner.contains_inclusive(at.start()))
            })
        else {
            return;
        };
        let Some(edits) = Self::written(sites, &found) else {
            return;
        };
        out.push(CodeAction {
            title: "Add the missing arms".to_owned(),
            edits,
            preferred: false,
            kind: ActionKind::QuickFix,
            fixes: Some(UNHANDLED_CASE),
            elsewhere: Vec::new(),
            creates: None,
        });
    }
}

impl AddMissingArms {
    /// The edits that add the arms, or `None` when the text is not one they can be placed in.
    fn written(sites: &SubjectSites<'_, '_>, found: &UnhandledCases) -> Option<Vec<TextEdit>> {
        let view = sites.view();
        let text = view.current_text()?;
        // A parse break inside the `match` means the arms read may not be the arms written.
        if view
            .syntax_problems()
            .iter()
            .any(|problem| found.whole.intersect(problem.range).is_some())
        {
            return None;
        }
        let closes = usize::from(found.whole.end()).checked_sub(1)?;
        if text.get(closes..=closes)? != "}" {
            return None;
        }
        let last = *found.arms.last()?;
        let after = usize::from(last.end());
        let comma = Self::comma_in(text.get(after..closes)?).map(|at| after + at);

        let short = phrost_model::short_name(found.enumeration.as_str());
        let (class, import) = Self::class_written(sites, found)?;
        let arms: Vec<String> = found
            .missing
            .iter()
            .map(|case| {
                format!(
                    "{class}::{case} => throw new \\LogicException('{short}::{case} is not handled.')"
                )
            })
            .collect();

        let at = |offset: usize| TextSize::try_from(offset).ok();
        let mut edits: Vec<TextEdit> = import.into_iter().collect();
        let brace_line = text[..closes].rfind('\n').map_or(0, |at| at + 1);
        if brace_line >= after && text[brace_line..closes].trim().is_empty() {
            let newline = match text.contains("\r\n") {
                true => "\r\n",
                false => "\n",
            };
            let indent = Self::arm_indent(text, last, brace_line, closes);
            let written: String = arms
                .iter()
                .map(|arm| format!("{indent}{arm},{newline}"))
                .collect();
            if comma.is_none() {
                edits.push(TextEdit::insert(last.end(), ","));
            }
            edits.push(TextEdit::insert(at(brace_line)?, written));
        } else {
            // The brace shares its line with an arm, so the new ones stay on that line too.
            let (from, lead) = match comma {
                Some(comma) => (at(comma + 1)?, " "),
                None => (last.end(), ", "),
            };
            edits.push(TextEdit::insert(from, format!("{lead}{}", arms.join(", "))));
        }
        Some(edits)
    }

    /// How a new arm names the enum, and the `use` line that needs, if any.
    fn class_written(
        sites: &SubjectSites<'_, '_>,
        found: &UnhandledCases,
    ) -> Option<(String, Option<TextEdit>)> {
        let view = sites.view();
        if let Some(condition) = found.spelled {
            let written = view
                .current_text()?
                .get(usize::from(condition.start())..usize::from(condition.end()))?;
            let (class, _) = written.rsplit_once("::")?;
            return Some((class.trim_end().to_owned(), None));
        }
        let offset = found.whole.start();
        let fqn = found.enumeration.as_str().trim_start_matches('\\');
        let short = phrost_model::short_name(fqn);
        let reached = view
            .resolve_name(offset, short, NameAnchor::Relative, ImportKind::ClassLike)
            .is_some_and(|location| location.fqn.as_str().eq_ignore_ascii_case(fqn));
        if reached {
            return Some((short.to_owned(), None));
        }
        Some(match view.import_for(offset, fqn, ImportKind::ClassLike) {
            Some(edit) => (short.to_owned(), Some(TextEdit::insert(edit.at, edit.text))),
            None => (format!("\\{fqn}"), None),
        })
    }

    /// What a new arm's line opens with: the last arm's indentation when it starts its own line,
    /// and one step past the closing brace's otherwise.
    fn arm_indent(text: &str, last: TextRange, brace_line: usize, closes: usize) -> String {
        let start = usize::from(last.start());
        let line = text[..start].rfind('\n').map_or(0, |at| at + 1);
        if text[line..start].trim().is_empty() {
            return AddMissingMethod::indent_at(text, start);
        }
        let brace = &text[brace_line..closes];
        match brace.contains('\t') {
            true => format!("{brace}\t"),
            false => format!("{brace}    "),
        }
    }

    /// Where the comma after the last arm stands in what follows it, comments skipped.
    fn comma_in(tail: &str) -> Option<usize> {
        let mut rest = tail;
        loop {
            rest = rest.trim_start();
            if rest.starts_with(',') {
                return Some(tail.len() - rest.len());
            }
            if let Some(comment) = rest.strip_prefix("/*") {
                rest = &comment[comment.find("*/")? + 2..];
            } else if rest.starts_with("//") || rest.starts_with('#') {
                rest = &rest[rest.find('\n')?..];
            } else {
                return None;
            }
        }
    }
}
