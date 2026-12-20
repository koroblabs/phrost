//! A string that holds another language: SQL, or markup.
//!
//! PHP keeps both in strings -- a query built by hand, a template in a heredoc -- and a client that
//! draws only our tokens shows each as one flat run of string colour, which is how a forty-line
//! `UNION` reads as a wall. An editor's own grammar injects a language by the heredoc's label at
//! best, and never into a quoted string. So the language is read the way a person reads it: from
//! the label where there is one (`<<<SQL`, `<<<HTML`, `<<<TWIG`), else from how the text begins --
//! a statement's first keyword, or a tag.
//!
//! Lexical and deliberately shallow. SQL is painted as its keywords, quoted values, numbers,
//! comments and `:named` placeholders, with the names a query chose left plain; markup as tags,
//! attributes and their values, with the text between left plain. Neither is parsed, and neither
//! needs to be: a colour per word is the whole of the question, and a string that only *looks* like
//! SQL loses nothing worse than a keyword coloured inside prose.

use phrost_model::{TextRange, TextSize};

use super::TokenKind;

/// The language a string's contents are written in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Language {
    Sql,
    Markup,
}

/// The words a statement can begin with, read case-insensitively.
const SQL_STARTS: &[&str] = &[
    "SELECT", "INSERT", "UPDATE", "DELETE", "WITH", "CREATE", "ALTER", "DROP", "TRUNCATE",
    "REPLACE", "SHOW", "EXPLAIN",
];

/// The SQL words painted as keywords, uppercase.
const SQL_KEYWORDS: &[&str] = &[
    "ADD",
    "ALL",
    "ALTER",
    "AND",
    "ANY",
    "AS",
    "ASC",
    "BETWEEN",
    "BY",
    "CASE",
    "CAST",
    "COLUMN",
    "CONSTRAINT",
    "CREATE",
    "CROSS",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DESCRIBE",
    "DISTINCT",
    "DROP",
    "ELSE",
    "END",
    "ESCAPE",
    "EXCEPT",
    "EXISTS",
    "EXPLAIN",
    "FALSE",
    "FETCH",
    "FOR",
    "FOREIGN",
    "FROM",
    "FULL",
    "GROUP",
    "HAVING",
    "IF",
    "IGNORE",
    "ILIKE",
    "IN",
    "INDEX",
    "INNER",
    "INSERT",
    "INTERSECT",
    "INTERVAL",
    "INTO",
    "IS",
    "JOIN",
    "KEY",
    "LATERAL",
    "LEFT",
    "LIKE",
    "LIMIT",
    "MERGE",
    "NATURAL",
    "NOT",
    "NULL",
    "OFFSET",
    "ON",
    "OR",
    "ORDER",
    "OUTER",
    "OVER",
    "PARTITION",
    "PRIMARY",
    "RECURSIVE",
    "REFERENCES",
    "REGEXP",
    "REPLACE",
    "RETURNING",
    "RIGHT",
    "ROWS",
    "SELECT",
    "SET",
    "SHOW",
    "TABLE",
    "THEN",
    "TRUE",
    "TRUNCATE",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USING",
    "VALUES",
    "VIEW",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
];

impl Language {
    /// The language a heredoc's label names, when it names one.
    pub(super) fn of_label(opening: &str) -> Option<Self> {
        let label = opening
            .trim_start_matches("<<<")
            .trim()
            .trim_matches(['"', '\'']);
        match label.to_ascii_uppercase().as_str() {
            "SQL" | "MYSQL" | "PGSQL" | "SQLITE" | "DQL" => Some(Self::Sql),
            "HTML" | "TWIG" | "XML" | "SVG" => Some(Self::Markup),
            _ => None,
        }
    }

    /// The language a string's text is written in, read off how it begins.
    pub(super) fn of_text(text: &str) -> Option<Self> {
        let text = text.trim_start();
        let bytes = text.as_bytes();
        if bytes.first() == Some(&b'<') {
            return match bytes.get(1) {
                Some(next) if next.is_ascii_alphabetic() || *next == b'!' => Some(Self::Markup),
                _ => None,
            };
        }
        let word: String = text
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        // A statement's first word, written in one case, and a clause after it that a statement of
        // that kind has. `Select a date from the list` is prose that begins the way a query does,
        // and capitalised -- which a query's keyword is not: it is `SELECT`, or `select`.
        let rest = &text[word.len()..];
        let followed = rest.starts_with([' ', '\n', '\t', '\r']);
        let upper = word.to_ascii_uppercase();
        let one_case = word == upper || word == word.to_ascii_lowercase();
        (followed
            && one_case
            && SQL_STARTS.contains(&upper.as_str())
            && Self::reads_as_sql(&upper, rest, word == upper))
        .then_some(Self::Sql)
    }

    /// Whether what follows a statement's first word goes on the way a statement does, asked of
    /// whole words: `update your settings` holds `SET` only inside a word. A query written in lower
    /// case also needs one of the signs prose does not use -- `*`, `,`, `.`, `=`, `(` -- because
    /// `select one from the list` is a sentence and `select id, name from t` is not.
    fn reads_as_sql(first: &str, rest: &str, upper_written: bool) -> bool {
        let upper = rest.to_ascii_uppercase();
        let words: Vec<&str> = upper
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|word| !word.is_empty())
            .collect();
        let has = |word: &str| words.contains(&word);
        let second = |of: &[&str]| words.first().is_some_and(|word| of.contains(word));
        let signs = upper_written || rest.contains(['*', ',', '.', '=', '(', '`']);
        match first {
            "SELECT" | "DELETE" => has("FROM") && signs,
            "INSERT" => has("INTO") && signs,
            "REPLACE" => second(&["INTO"]) && signs,
            "UPDATE" => has("SET") && rest.contains('='),
            "WITH" => has("AS") && has("SELECT") && rest.contains('('),
            "CREATE" | "ALTER" | "DROP" => second(&[
                "TABLE",
                "INDEX",
                "VIEW",
                "DATABASE",
                "SCHEMA",
                "TRIGGER",
                "TEMPORARY",
                "UNIQUE",
                "OR",
                "IF",
                "COLUMN",
                "FUNCTION",
                "PROCEDURE",
                "SEQUENCE",
            ]),
            "TRUNCATE" => second(&["TABLE"]),
            "SHOW" => second(&[
                "TABLES",
                "COLUMNS",
                "INDEX",
                "INDEXES",
                "CREATE",
                "DATABASES",
                "VARIABLES",
                "STATUS",
                "GRANTS",
                "PROCESSLIST",
            ]),
            "EXPLAIN" => second(&["SELECT", "ANALYZE", "UPDATE", "DELETE", "INSERT"]),
            _ => false,
        }
    }

    /// Every painted run of `text`, which starts at `at` in the file.
    pub(super) fn paint(self, text: &str, at: TextSize) -> Vec<(TextRange, TokenKind)> {
        let mut out = Vec::new();
        match self {
            Self::Sql => Self::paint_sql(text.as_bytes(), &mut |range, kind| {
                out.push((shifted(range, at), kind));
            }),
            Self::Markup => Self::paint_markup(text.as_bytes(), &mut |range, kind| {
                out.push((shifted(range, at), kind));
            }),
        }
        out
    }

    fn paint_sql(bytes: &[u8], push: &mut dyn FnMut(std::ops::Range<usize>, TokenKind)) {
        let mut at = 0;
        while at < bytes.len() {
            let byte = bytes[at];
            let start = at;
            match byte {
                b'-' if bytes.get(at + 1) == Some(&b'-') => {
                    at = until(bytes, at, |b| b == b'\n');
                    push(start..at, TokenKind::Comment);
                }
                b'/' if bytes.get(at + 1) == Some(&b'*') => {
                    at = find(bytes, at + 2, b"*/").map_or(bytes.len(), |end| end + 2);
                    push(start..at, TokenKind::Comment);
                }
                b'\'' => {
                    at = quoted_end(bytes, at, b'\'');
                    push(start..at, TokenKind::Str);
                }
                b':' if bytes
                    .get(at + 1)
                    .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
                    && (at == 0 || bytes[at - 1] != b':') =>
                {
                    at = until(bytes, at + 1, |b| !is_word(b));
                    push(start..at, TokenKind::Parameter);
                }
                b'0'..=b'9' if at == 0 || !is_word(bytes[at - 1]) => {
                    at = until(bytes, at, |b| !(b.is_ascii_digit() || b == b'.'));
                    if at == bytes.len() || !is_word(bytes[at]) {
                        push(start..at, TokenKind::Number);
                    }
                }
                b if b.is_ascii_alphabetic() || b == b'_' => {
                    at = until(bytes, at, |b| !is_word(b));
                    // A name qualified by a table -- `n.type` -- is the table's, whatever it spells.
                    let qualified = start > 0 && bytes[start - 1] == b'.';
                    let word = std::str::from_utf8(&bytes[start..at])
                        .unwrap_or_default()
                        .to_ascii_uppercase();
                    if !qualified && SQL_KEYWORDS.contains(&word.as_str()) {
                        push(start..at, TokenKind::Keyword);
                    } else if !qualified && bytes.get(at) == Some(&b'(') {
                        push(start..at, TokenKind::Function);
                    }
                }
                _ => at += 1,
            }
        }
    }

    fn paint_markup(bytes: &[u8], push: &mut dyn FnMut(std::ops::Range<usize>, TokenKind)) {
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] != b'<' {
                at += 1;
                continue;
            }
            let start = at;
            if bytes[at..].starts_with(b"<!--") {
                at = find(bytes, at + 4, b"-->").map_or(bytes.len(), |end| end + 3);
                push(start..at, TokenKind::Comment);
                continue;
            }
            let mut name = at + 1;
            if matches!(bytes.get(name), Some(b'/' | b'!')) {
                name += 1;
            }
            if !bytes.get(name).is_some_and(u8::is_ascii_alphabetic) {
                at += 1;
                continue;
            }
            at = until(bytes, name, |b| !(is_word(b) || b == b'-' || b == b':'));
            push(name..at, TokenKind::Type);
            // The attributes, up to the `>` that closes the tag.
            while at < bytes.len() && bytes[at] != b'>' {
                let byte = bytes[at];
                if byte.is_ascii_alphabetic() || matches!(byte, b'_' | b':' | b'@') {
                    let from = at;
                    at = until(bytes, at, |b| {
                        !(is_word(b) || matches!(b, b'-' | b':' | b'.' | b'@'))
                    });
                    push(from..at, TokenKind::Property);
                } else if byte == b'=' {
                    at += 1;
                    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                        at += 1;
                    }
                    let from = at;
                    at = match bytes.get(at) {
                        Some(&quote @ (b'"' | b'\'')) => quoted_end(bytes, at, quote),
                        _ => until(bytes, at, |b| b.is_ascii_whitespace() || b == b'>'),
                    };
                    if at > from {
                        push(from..at, TokenKind::Str);
                    }
                } else if byte == b'<' {
                    // A tag that never closed: the next one starts here.
                    break;
                } else {
                    at += 1;
                }
            }
        }
    }
}

fn shifted(range: std::ops::Range<usize>, at: TextSize) -> TextRange {
    let start = TextSize::try_from(range.start).unwrap_or_default();
    let end = TextSize::try_from(range.end).unwrap_or_default();
    TextRange::new(at + start, at + end)
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The first position from `at` where `stop` holds, or the end.
fn until(bytes: &[u8], at: usize, stop: impl Fn(u8) -> bool) -> usize {
    bytes[at.min(bytes.len())..]
        .iter()
        .position(|&b| stop(b))
        .map_or(bytes.len(), |found| at + found)
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    bytes
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|found| from + found)
}

/// The end of a quoted run starting at `at`, past its closing quote; a doubled quote is one quote
/// inside it, as SQL writes one, and so is a backslashed one, as MySQL and an attribute do.
fn quoted_end(bytes: &[u8], at: usize, quote: u8) -> usize {
    let mut index = at + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b if b == quote && bytes.get(index + 1) == Some(&quote) => index += 2,
            b if b == quote => return index + 1,
            _ => index += 1,
        }
    }
    bytes.len()
}
