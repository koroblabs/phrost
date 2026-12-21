//! A parenthesized list -- parameters or arguments -- with one item more at its end.

use phrost_model::{TextRange, TextSize};

use super::super::TextEdit;

/// The items between a pair of parentheses, by where each is written.
pub(super) struct Listed<'a> {
    pub(super) text: &'a str,
    pub(super) items: &'a [TextRange],
    /// Where the closing parenthesis stands.
    pub(super) closes: usize,
}

impl Listed<'_> {
    /// The edit that writes `item` last: on a line of its own where the last one has one, with a
    /// trailing comma where the list has one.
    ///
    /// `None` when anything but commas and whitespace stands between the items. A comment there is
    /// about the item beside it, `...` and `name:` change which parameter an argument fills, and
    /// text the ranges no longer describe is somebody else's edit.
    pub(super) fn with(&self, item: &str) -> Option<TextEdit> {
        let Self {
            text,
            items,
            closes,
        } = *self;
        if text.get(closes..=closes)? != ")" {
            return None;
        }
        let at = |offset: usize| TextSize::try_from(offset).ok();
        let (Some(first), Some(last)) = (items.first(), items.last()) else {
            let opens = text[..closes].trim_end();
            return opens
                .ends_with('(')
                .then(|| {
                    Some(TextEdit::replace(
                        TextRange::new(at(opens.len())?, at(closes)?),
                        item,
                    ))
                })
                .flatten();
        };
        if !text
            .get(..usize::from(first.start()))?
            .trim_end()
            .ends_with('(')
        {
            return None;
        }
        for pair in items.windows(2) {
            let between = text.get(usize::from(pair[0].end())..usize::from(pair[1].start()))?;
            if between.trim() != "," {
                return None;
            }
        }
        let end = usize::from(last.end());
        let tail = text.get(end..closes)?;
        let comma = match tail.trim() {
            "" => None,
            "," => Some(end + tail.find(',')? + 1),
            _ => return None,
        };
        let line = text[..usize::from(last.start())]
            .rfind('\n')
            .map_or(0, |at| at + 1);
        let before = &text[line..usize::from(last.start())];
        let separator = match before.trim().is_empty() {
            true => format!("\n{before}"),
            false => " ".to_owned(),
        };
        Some(match comma {
            Some(after) => TextEdit::insert(at(after)?, format!("{separator}{item},")),
            None => TextEdit::insert(last.end(), format!(",{separator}{item}")),
        })
    }
}
