//! The `@param` tags of a parameter that is going, or trading places with the one beside it.

use phrost_model::{TextRange, TextSize};
use phrost_view::{Docblock, IndexView};

use super::pieces::Piece;

/// One tag with the lines its text goes on over.
struct Tag<'t> {
    /// In lower case, without the `@`.
    name: String,
    text: &'t str,
    /// From the `@` to the last character written.
    written: std::ops::Range<usize>,
    /// The lines it has to itself, line break included. `None` for one sharing a line with the
    /// comment's own marks.
    lines: Option<std::ops::Range<usize>>,
}

impl<'t> Tag<'t> {
    fn all(text: &'t str) -> Vec<Self> {
        let mut found: Vec<Self> = Vec::new();
        let mut open = false;
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            let start = at;
            at += line.len();
            let body = line.trim_end();
            let closes = body.ends_with("*/");
            let ends = start + body.trim_end_matches("*/").trim_end().len();
            let said = body
                .trim_start()
                .trim_start_matches(['/', '*'])
                .trim_start();
            if let Some(tag) = said.strip_prefix('@') {
                let opens = start + line.find('@').unwrap_or_default();
                let shares = closes || body.trim_start().starts_with("/**");
                found.push(Self {
                    name: tag[..tag.find(char::is_whitespace).unwrap_or(tag.len())]
                        .to_ascii_lowercase(),
                    text: "",
                    written: opens..ends,
                    lines: (!shares).then_some(start..at),
                });
                open = !closes;
            } else if closes || said.is_empty() {
                open = false;
            } else if open && let Some(tag) = found.last_mut() {
                tag.written.end = ends;
                if let Some(lines) = &mut tag.lines {
                    lines.end = at;
                }
            }
        }
        for tag in &mut found {
            tag.text = &text[tag.written.clone()];
        }
        found
    }

    /// The tags that document the parameter called `name`, in every tool's spelling.
    fn about(text: &'t str, name: &str) -> Vec<Self> {
        Self::all(text)
            .into_iter()
            .filter(|tag| tag.name.contains("param") && tag.subject() == Some(name))
            .collect()
    }

    /// The variable the tag is about: the first outside the brackets of its type, since
    /// `callable(int $id): void $each` is about `$each`.
    fn subject(&self) -> Option<&'t str> {
        let mut depth = 0_usize;
        for (at, ch) in self.text.char_indices() {
            match ch {
                '(' | '<' | '{' | '[' => depth += 1,
                ')' | '>' | '}' | ']' => depth = depth.saturating_sub(1),
                '$' if depth == 0 => return Some(variable_from(&self.text[at + 1..])),
                _ => {}
            }
        }
        None
    }
}

fn variable_from(text: &str) -> &str {
    let ends = text
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    &text[..ends]
}

/// What a docblock loses with a parameter called `name`.
pub(super) fn removed(view: &IndexView<'_>, docblock: &Docblock, name: &str) -> Vec<Piece> {
    let text = &*docblock.text;
    let tags = Tag::about(text, name);
    if tags.is_empty() {
        return Vec::new();
    }
    let mut left = String::new();
    let mut at = 0;
    for tag in &tags {
        left.push_str(&text[at..tag.written.start]);
        at = tag.written.end;
    }
    left.push_str(&text[at..]);
    if left
        .chars()
        .all(|c| matches!(c, '*' | '/') || c.is_whitespace())
    {
        // The whole of it, with the line it would leave behind.
        let after = view
            .current_text()
            .and_then(|text| text.get(usize::from(docblock.range.end())..))
            .map_or(0, |rest| rest.len() - rest.trim_start().len());
        return size(after)
            .map(|after| {
                Piece::Cut(TextRange::new(
                    docblock.range.start(),
                    docblock.range.end() + after,
                ))
            })
            .into_iter()
            .collect();
    }
    tags.iter()
        .filter_map(|tag| {
            let Some(mut lines) = tag.lines.clone() else {
                return Some(Piece::Cut(placed(docblock, &tag.written)?));
            };
            // The blank line that set it apart, where nothing is left to set apart.
            let above = text[..lines.start.saturating_sub(1)]
                .rfind('\n')
                .map_or(0, |at| at + 1)..lines.start;
            let below = text[lines.end..].lines().next().unwrap_or_default().trim();
            if text[above.clone()].trim() == "*" && matches!(below, "*" | "*/") {
                lines.start = above.start;
            }
            Some(Piece::Cut(placed(docblock, &lines)?))
        })
        .collect()
}

/// The tags of `first` and `second` the other way about, where each has one and in that order.
pub(super) fn traded(docblock: &Docblock, first: &str, second: &str) -> Vec<Piece> {
    let theirs = Tag::about(&docblock.text, second);
    Tag::about(&docblock.text, first)
        .iter()
        .filter_map(|tag| {
            let other = theirs.iter().find(|other| other.name == tag.name)?;
            if other.written.start < tag.written.start {
                return None;
            }
            Some(Piece::trade(
                placed(docblock, &tag.written)?,
                placed(docblock, &other.written)?,
            ))
        })
        .flatten()
        .collect()
}

/// Whether a tag that is not about the parameter alone reads it: `@return ($x is null ? A : B)`,
/// `@phpstan-assert int $x`.
pub(super) fn is_read_elsewhere(docblock: &Docblock, name: &str) -> bool {
    Tag::all(&docblock.text)
        .iter()
        .filter(|tag| tag.name.ends_with("return") || tag.name.contains("assert"))
        .any(|tag| {
            tag.text
                .match_indices('$')
                .any(|(at, _)| variable_from(&tag.text[at + 1..]) == name)
        })
}

fn placed(docblock: &Docblock, range: &std::ops::Range<usize>) -> Option<TextRange> {
    let start = docblock.range.start();
    Some(TextRange::new(
        start + size(range.start)?,
        start + size(range.end)?,
    ))
}

fn size(offset: usize) -> Option<TextSize> {
    TextSize::try_from(offset).ok()
}
