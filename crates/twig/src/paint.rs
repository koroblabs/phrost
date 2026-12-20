//! What each token inside a template's tags is, for an editor to colour.
//!
//! Read off the lexer's tokens and their neighbours, the way a grammar would: what a word is in Twig
//! is settled by what stands beside it -- the first word of a `{% %}` is its tag, a word after `|`
//! a filter, after `.` an attribute, before `(` a function. Nothing here asks what a name holds;
//! a variable is coloured as one whether anything declares it or not.
//!
//! The markup between tags is not painted here. It is the host's to colour -- HTML, as a string
//! holding markup is painted where the string is -- and a template's tags are drawn over it.

use std::ops::Range;

use crate::lexer::{self, TokenKind};

/// One painted token: its bytes in the template and what it is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Painted {
    pub range: Range<usize>,
    pub kind: PaintKind,
}

/// What a token inside a tag is, in the vocabulary an editor colours by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaintKind {
    /// `{{`, `{%`, `}}` and `%}`: the frame, as `<?php` is PHP's.
    Delimiter,
    /// A tag's own name -- `if`, `for`, `endfor`, `set` -- and a word that is an operator or a
    /// constant: `not`, `in`, `is`, `true`, `null`.
    Keyword,
    Variable,
    /// What `.name` reads off a value, and a key in a `{ key: value }` mapping.
    Attribute,
    /// What `.name(...)` calls on a value.
    Method,
    /// A filter after `|`, and a function called by name.
    Function,
    String,
    Number,
    Comment,
}

/// Words that are Twig's own rather than a name the template chose: its operators spelled as words,
/// its constants, and the words a test or a tag's clauses are written with.
const KEYWORDS: &[&str] = &[
    "not",
    "in",
    "is",
    "and",
    "or",
    "xor",
    "b-and",
    "b-or",
    "b-xor",
    "matches",
    "starts",
    "ends",
    "with",
    "only",
    "as",
    "if",
    "else",
    "true",
    "false",
    "null",
    "none",
    "defined",
    "empty",
    "same",
    "divisible",
    "by",
    "even",
    "odd",
    "iterable",
    "ignore",
    "missing",
    "from",
    "import",
    "TRUE",
    "FALSE",
    "NULL",
];

/// Every token inside every tag of `text`, painted, in order.
pub fn paint(text: &str) -> Vec<Painted> {
    let tokens = lexer::tokens(text);
    let mut out = Vec::with_capacity(tokens.len());
    // The first word after `{%` names the tag.
    let mut tag_name_next = false;
    for (index, token) in tokens.iter().enumerate() {
        let previous = index.checked_sub(1).map(|at| &tokens[at]);
        let next = tokens.get(index + 1);
        let kind = match token.kind {
            TokenKind::Comment => Some(PaintKind::Comment),
            TokenKind::PrintOpen | TokenKind::Close => Some(PaintKind::Delimiter),
            TokenKind::StatementOpen => {
                tag_name_next = true;
                out.push(Painted {
                    range: token.range.clone(),
                    kind: PaintKind::Delimiter,
                });
                continue;
            }
            TokenKind::Number => Some(PaintKind::Number),
            TokenKind::String(_) => Some(PaintKind::String),
            TokenKind::Punctuation | TokenKind::Operator => None,
            TokenKind::Name => {
                let word = &text[token.range.clone()];
                let after = |what: &str| {
                    previous.is_some_and(|previous| {
                        previous.kind == TokenKind::Punctuation
                            && &text[previous.range.clone()] == what
                    })
                };
                let before = |what: &str| {
                    next.is_some_and(|next| {
                        next.kind == TokenKind::Punctuation && &text[next.range.clone()] == what
                    })
                };
                Some(if tag_name_next {
                    PaintKind::Keyword
                } else if after(".") && before("(") {
                    PaintKind::Method
                } else if after(".") {
                    PaintKind::Attribute
                } else if after("|") || before("(") {
                    PaintKind::Function
                } else if KEYWORDS.contains(&word) {
                    PaintKind::Keyword
                } else if before(":") && (after("{") || after(",")) {
                    PaintKind::Attribute
                } else {
                    PaintKind::Variable
                })
            }
        };
        tag_name_next = false;
        if let Some(kind) = kind {
            out.push(Painted {
                range: token.range.clone(),
                kind,
            });
        }
    }
    out
}
