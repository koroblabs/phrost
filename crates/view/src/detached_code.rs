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

    /// The first offset from `at` on that is neither white space nor inside a comment.
    pub(crate) fn past_blank(&self, mut at: usize) -> usize {
        loop {
            let rest = self.text.get(at..).unwrap_or_default();
            at += rest.len() - rest.trim_start().len();
            let comment = self
                .hir
                .comment_ranges()
                .iter()
                .find(|comment| usize::from(comment.start()) == at);
            match comment {
                Some(comment) => at = usize::from(comment.end()),
                None => return at,
            }
        }
    }

    /// `range` with a comment that ends its last line, or `None` where it shares a line with any
    /// other code: a brace cannot go between the two.
    pub(crate) fn whole_lines(&self, range: TextRange) -> Option<TextRange> {
        let start = usize::from(range.start());
        let line = self.text[..start].rfind('\n').map_or(0, |at| at + 1);
        if !self.text[line..start].trim().is_empty() {
            return None;
        }
        let end = usize::from(range.end());
        let rest = self.text[end..].split('\n').next().unwrap_or_default();
        if rest.trim().is_empty() {
            return Some(range);
        }
        let from = end + (rest.len() - rest.trim_start().len());
        self.hir
            .comment_ranges()
            .iter()
            .find(|comment| usize::from(comment.start()) == from)
            // A `//` comment may hold its own line break.
            .filter(|comment| self.slice(**comment).trim_end() == rest.trim())
            .and_then(|comment| {
                let written = from + self.slice(*comment).trim_end().len();
                Some(TextRange::new(
                    range.start(),
                    TextSize::try_from(written).ok()?,
                ))
            })
    }

    /// Where `wanted` is, when it is the next thing written from `at` on.
    pub(crate) fn next(&self, at: usize, wanted: char) -> Option<usize> {
        let found = self.past_blank(at);
        self.text.get(found..)?.starts_with(wanted).then_some(found)
    }

    /// Where the brace opened at `opens` closes, given where the last statement inside it ends.
    pub(crate) fn brace_after(&self, opens: usize, last: Option<TextSize>) -> Option<usize> {
        let mut at = last.map_or(opens + 1, usize::from);
        // An empty statement is not in the tree.
        while let Some(empty) = self.next(at, ';') {
            at = empty + 1;
        }
        self.next(at, '}')
    }

    /// The code of `range`, written `from` deep, at the depth `to`. Its first line comes without
    /// any: that much is already there.
    pub(crate) fn at_depth(&self, range: TextRange, from: &str, to: &str) -> String {
        let strings: Vec<TextRange> = self.strings_across_lines(range).collect();
        reindented(
            self.slice(range),
            usize::from(range.start()),
            &strings,
            from,
            to,
        )
    }

    /// The strings of `range` with a line break in them.
    pub(crate) fn strings_across_lines(&self, range: TextRange) -> impl Iterator<Item = TextRange> {
        self.hir
            .string_literals()
            .filter(move |string| range.contains_range(*string))
            .filter(|string| self.slice(*string).contains('\n'))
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
        const OF_THE_FUNCTION: [&str; 9] = [
            "yield",
            // Both count the calls above them, and there would be one more or one fewer.
            "debug_backtrace",
            "debug_print_backtrace",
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

/// `code`, which begins at `start` and is written `from` deep, at the depth `to`.
///
/// A line that begins inside one of `strings` is part of a value, and moving it would change what
/// the program says.
pub fn reindented(code: &str, start: usize, strings: &[TextRange], from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut at = start;
    for line in code.split_inclusive('\n') {
        let here = at;
        at += line.len();
        let is_data = strings
            .iter()
            .any(|string| usize::from(string.start()) < here && here < usize::from(string.end()));
        if here == start || is_data || line.trim().is_empty() {
            out.push_str(line);
            continue;
        }
        out.push_str(to);
        // A line that starts further out than the code did has less to take off.
        let shared = line
            .bytes()
            .zip(from.bytes())
            .take_while(|(has, takes)| has == takes)
            .count();
        out.push_str(&line[shared..]);
    }
    out
}
