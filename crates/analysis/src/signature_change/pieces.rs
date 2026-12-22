//! Edits that may sit inside one another.
//!
//! `$this->trim($this->trim($a, 1), 2)` with its arguments traded has an edit inside the text
//! another edit moves, and a client applies neither of two edits that overlap. So what is planned
//! is where text goes rather than what the text is, and the text is read once every piece is known
//! -- with the pieces inside it already applied.

use phrost_model::{TextRange, TextSize};
use phrost_view::IndexView;

use crate::TextEdit;

/// One planned change to the file's text.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Piece {
    Cut(TextRange),
    /// What is at `from`, as it will be, written over `at`.
    Put {
        at: TextRange,
        from: TextRange,
    },
    Insert {
        at: TextSize,
        text: String,
    },
}

impl Piece {
    pub(super) fn at(&self) -> TextRange {
        match self {
            Self::Cut(at) | Self::Put { at, .. } => *at,
            Self::Insert { at, .. } => TextRange::empty(*at),
        }
    }

    /// The two pieces that make `first` and `second` trade places.
    pub(super) fn trade(first: TextRange, second: TextRange) -> [Self; 2] {
        [
            Self::Put {
                at: first,
                from: second,
            },
            Self::Put {
                at: second,
                from: first,
            },
        ]
    }
}

/// The planned pieces as edits, the outermost ones only and in the order they are written.
pub(super) fn as_edits(text: &str, pieces: &[Piece]) -> Vec<TextEdit> {
    let whole = TextRange::up_to(TextSize::of(text));
    outermost(pieces, whole, None)
        .into_iter()
        .map(|piece| TextEdit {
            range: piece.at(),
            text: written(text, pieces, piece),
        })
        .collect()
}

/// The pieces directly inside `within`, leaving out `itself` -- the piece whose text is being read.
fn outermost(pieces: &[Piece], within: TextRange, itself: Option<TextRange>) -> Vec<&Piece> {
    let mut inside: Vec<&Piece> = pieces
        .iter()
        .filter(|piece| within.contains_range(piece.at()) && Some(piece.at()) != itself)
        .collect();
    inside.sort_by_key(|piece| (piece.at().start(), std::cmp::Reverse(piece.at().end())));
    let mut kept: Vec<&Piece> = Vec::new();
    for piece in inside {
        // A label written where a moved argument starts is part of what moves.
        let covered = kept.iter().any(|outer| {
            outer.at().contains_range(piece.at()) && !outer.at().is_empty() && **outer != *piece
        });
        if !covered && !kept.contains(&piece) {
            kept.push(piece);
        }
    }
    kept
}

fn written(text: &str, pieces: &[Piece], piece: &Piece) -> String {
    match piece {
        Piece::Cut(_) => String::new(),
        Piece::Insert { text, .. } => text.clone(),
        Piece::Put { from, .. } => {
            let mut out = String::new();
            let mut at = from.start();
            for inner in outermost(pieces, *from, Some(*from)) {
                out.push_str(&text[usize::from(at)..usize::from(inner.at().start())]);
                out.push_str(&written(text, pieces, inner));
                at = inner.at().end();
            }
            out.push_str(&text[usize::from(at)..usize::from(from.end())]);
            out
        }
    }
}

/// One item of a list between brackets, with the comments written about it.
struct Item<'t> {
    text: &'t str,
    /// The item and the comments before it: over it, or `/* raw */ true`.
    led: TextRange,
    /// After the comma that follows it, or after itself where none does.
    ends: usize,
    has_comma: bool,
    /// A comment after that and up to the end of the line, with the space before it.
    trailing: Option<TextRange>,
}

impl<'t> Item<'t> {
    fn read(view: &IndexView<'t>, item: TextRange) -> Option<Self> {
        let text = view.current_text()?;
        let mut starts = usize::from(item.start());
        loop {
            let before = text[..starts].trim_end().len();
            let Some(comment) = view.comment_until(size(before)?) else {
                break;
            };
            let opens = usize::from(comment.start());
            let own_line = text[..opens]
                .rsplit('\n')
                .next()
                .is_some_and(|line| line.trim().is_empty());
            if !own_line && text[before..starts].contains('\n') {
                break;
            }
            starts = opens;
        }
        let after = blank_to(text, usize::from(item.end()));
        let has_comma = text[after..].starts_with(',');
        let ends = match has_comma {
            true => after + 1,
            false => usize::from(item.end()),
        };
        let spaces = text[ends..].len() - text[ends..].trim_start_matches([' ', '\t']).len();
        let trailing = view
            .comment_from(size(ends + spaces)?)
            .filter(|&to| text[usize::from(to)..].starts_with(['\n', '\r']))
            .and_then(|to| Some(TextRange::new(size(ends)?, to)));
        Some(Self {
            text,
            led: TextRange::new(size(starts)?, item.end()),
            ends,
            has_comma,
            trailing,
        })
    }

    fn ends_with_its_comment(&self) -> usize {
        self.trailing
            .map_or(self.ends, |comment| usize::from(comment.end()))
    }

    /// Where a comment about it could go: only at the end of a line, or it would take the code
    /// after it along.
    fn takes_a_comment(&self) -> Option<TextSize> {
        let rest = self.text[self.ends..].lines().next().unwrap_or_default();
        match rest.trim().is_empty() {
            true => size(self.ends),
            false => None,
        }
    }
}

/// What makes two items of one list trade places, the comments about each going with it.
pub(super) fn traded(
    view: &IndexView<'_>,
    first: TextRange,
    second: TextRange,
) -> Option<Vec<Piece>> {
    let (one, other) = (Item::read(view, first)?, Item::read(view, second)?);
    let mut pieces = Piece::trade(one.led, other.led).to_vec();
    let moved = |from: TextRange, to: &Item<'_>| {
        let at = to.takes_a_comment()?;
        let text = view.text_in(from)?.to_owned();
        Some([Piece::Cut(from), Piece::Insert { at, text }])
    };
    match (one.trailing, other.trailing) {
        (Some(from), Some(to)) => pieces.extend(Piece::trade(from, to)),
        (Some(from), None) => pieces.extend(moved(from, &other).into_iter().flatten()),
        (None, Some(from)) => pieces.extend(moved(from, &one).into_iter().flatten()),
        (None, None) => {}
    }
    Some(pieces)
}

/// What to insert so that `text` is the last item of a list whose brackets open after `from`: on a
/// line of its own where the last one has one. `None` where there is no such list.
pub(super) fn appended(
    view: &IndexView<'_>,
    items: &[TextRange],
    from: TextSize,
    text: &str,
) -> Option<Vec<Piece>> {
    let insert = |at: usize, text: String| {
        Some(Piece::Insert {
            at: size(at)?,
            text,
        })
    };
    let source = view.current_text()?;
    let Some(&last) = items.last() else {
        let opens = blank_to(source, usize::from(from));
        return Some(vec![match source[opens..].starts_with('(') {
            true => insert(opens + 1, text.to_owned())?,
            // `new Order`, which may leave them out.
            false => insert(usize::from(from), format!("({text})"))?,
        }]);
    };
    let last = Item::read(view, last)?;
    let line = source[..usize::from(last.led.start())]
        .rsplit('\n')
        .next()
        .unwrap_or_default();
    if !line.trim().is_empty() {
        let comma = if last.has_comma { "" } else { "," };
        return Some(vec![insert(last.ends, format!("{comma} {text}"))?]);
    }
    let ends = last.ends_with_its_comment();
    Some(match (last.has_comma, ends == last.ends) {
        (true, _) => vec![insert(ends, format!("\n{line}{text},"))?],
        (false, true) => vec![insert(ends, format!(",\n{line}{text}"))?],
        (false, false) => vec![
            insert(last.ends, ",".to_owned())?,
            insert(ends, format!("\n{line}{text}"))?,
        ],
    })
}

/// What to cut so that `items[at]` is gone from its list, with its comma and its comments.
pub(super) fn without(view: &IndexView<'_>, items: &[TextRange], at: usize) -> Option<TextRange> {
    let item = Item::read(view, *items.get(at)?)?;
    let text = item.text;
    if let Some(&next) = items.get(at + 1) {
        // Up to the next one, whose own comments stay with it.
        let next = Item::read(view, next)?.led.start();
        return Some(TextRange::new(item.led.start(), next));
    }
    let ends = item.ends_with_its_comment();
    let opens = text[..usize::from(item.led.start())].trim_end().len();
    let Some(before) = at.checked_sub(1) else {
        // The only one: nothing is left between the brackets.
        let closes = blank_to(text, ends);
        return match text[..opens].ends_with('(') && text[closes..].starts_with(')') {
            true => Some(TextRange::new(size(opens)?, size(closes)?)),
            false => Some(TextRange::new(item.led.start(), size(ends)?)),
        };
    };
    let before = usize::from(items[before].end());
    // The comma before goes with it, unless the list ends in one or a comment stands after it.
    let bare = text.get(before..opens)?.trim() == ",";
    let from = match bare && !item.has_comma {
        true => before,
        false => opens,
    };
    Some(TextRange::new(size(from)?, size(ends)?))
}

/// The first offset from `from` on that is not blank.
fn blank_to(text: &str, from: usize) -> usize {
    from + (text[from..].len() - text[from..].trim_start().len())
}

fn size(offset: usize) -> Option<TextSize> {
    TextSize::try_from(offset).ok()
}
