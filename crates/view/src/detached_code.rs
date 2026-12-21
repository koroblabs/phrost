//! What the text of a selection says that its tree does not: comments around it, a `break 2`, and
//! the words that ask about the function they are written in.

use phrost_hir::{FileHir, MemberData};
use phrost_model::{TextRange, TextSize};

/// The open file, for the questions its tree has no answer to.
pub(crate) struct Code<'a> {
    pub(crate) hir: &'a FileHir,
    pub(crate) text: &'a str,
}

impl Code<'_> {
    pub(crate) fn slice(&self, range: TextRange) -> &str {
        self.text
            .get(usize::from(range.start())..usize::from(range.end()))
            .unwrap_or_default()
    }

    /// The code and whatever comments were selected around it. `None` when the selection cuts one,
    /// or reaches something that is neither.
    pub(crate) fn with_comments(&self, selected: TextRange, code: TextRange) -> Option<TextRange> {
        for part in [
            TextRange::new(selected.start(), code.start()),
            TextRange::new(code.end(), selected.end().max(code.end())),
        ] {
            let mut rest = part.start();
            for comment in self.hir.comment_ranges() {
                if comment.end() <= rest || comment.start() >= part.end() {
                    continue;
                }
                if comment.start() < rest || !part.contains_range(*comment) {
                    return None;
                }
                if !self
                    .slice(TextRange::new(rest, comment.start()))
                    .trim()
                    .is_empty()
                {
                    return None;
                }
                rest = comment.end();
            }
            if !self
                .slice(TextRange::new(rest, part.end()))
                .trim()
                .is_empty()
            {
                return None;
            }
        }
        Some(TextRange::new(
            selected.start().min(code.start()),
            selected.end().max(code.end()),
        ))
    }

    /// The words of a range, strings and comments aside, each with where it begins.
    pub(crate) fn words(&self, range: TextRange) -> impl Iterator<Item = (usize, &str)> {
        let from = usize::from(range.start());
        self.slice(range)
            .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .scan(from, |at, word| {
                let here = *at;
                // Past the word and the one character that ended it.
                let next = here + word.len();
                *at = next
                    + self.text[next.min(self.text.len())..]
                        .chars()
                        .next()
                        .map_or(0, char::len_utf8);
                Some((here, word))
            })
            .filter(|(at, word)| {
                !word.is_empty()
                    && TextSize::try_from(*at).is_ok_and(|at| {
                        !self.hir.string_literals().any(|string| string.contains(at))
                            && !self
                                .hir
                                .comment_ranges()
                                .iter()
                                .any(|comment| comment.contains(at))
                    })
            })
    }

    pub(crate) fn holds_word(&self, range: TextRange, wanted: &str) -> bool {
        self.words(range)
            .any(|(_, word)| word.eq_ignore_ascii_case(wanted))
    }

    /// Whether the code says something about the function it is written in, which another function
    /// would answer differently -- or hands control somewhere no call can.
    pub(crate) fn means_something_else_elsewhere(&self, range: TextRange) -> bool {
        const OF_THE_FUNCTION: [&str; 7] = [
            "yield",
            "func_get_args",
            "func_get_arg",
            "func_num_args",
            "get_defined_vars",
            "__FUNCTION__",
            "__METHOD__",
        ];
        self.slice(range).contains("?>")
            || self.words(range).any(|(at, word)| {
                OF_THE_FUNCTION
                    .iter()
                    .any(|of| word.eq_ignore_ascii_case(of))
                    && !self.text[..at].ends_with(['$', '>', ':'])
            })
    }

    /// How many loops a `break` or `continue` leaves: the number written after it, or one.
    pub(crate) fn levels_left(&self, jump: TextRange) -> Option<usize> {
        let after = self.slice(jump).trim_end_matches(';').trim();
        let number = after.trim_start_matches(|ch: char| ch.is_ascii_alphabetic());
        match number.trim() {
            "" => Some(1),
            number => number.parse().ok(),
        }
    }

    pub(crate) fn inside_a_string(&self, range: TextRange) -> bool {
        let before = &self.text[..usize::from(range.start())];
        before.ends_with(['"', '`'])
            || before.ends_with("\"{")
            || before.ends_with("${")
            || self.hir.string_literals().any(|string| {
                string.end() == range.start()
                    || (string.end() + TextSize::from(1) == range.start() && before.ends_with('{'))
            })
    }

    pub(crate) fn returns_a_reference(&self, method: &MemberData) -> bool {
        self.text[..usize::from(method.name_range.start())]
            .trim_end()
            .ends_with('&')
    }
}
