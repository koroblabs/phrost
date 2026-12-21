//! A closure written out as the arrow function that means the same.
//!
//! Which closures qualify is [`phrost_body::arrow_convertible_at`]. What is decided here takes the
//! text: the header is kept as written, with the keyword shortened and the `use` clause cut.

use phrost_model::TextRange;

use crate::view::IndexView;

/// The rewrite of one closure.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ArrowConversion {
    pub range: TextRange,
    pub text: String,
}

impl IndexView<'_> {
    /// The arrow function the closure whose header holds `at` could be.
    pub fn arrow_conversion_at(&self, at: TextRange) -> Option<ArrowConversion> {
        // A template's text is not the PHP the positions were read from.
        if self.is_template() {
            return None;
        }
        let open = self.current()?;
        let hir = open.hir();
        let found = phrost_body::arrow_convertible_at(hir, at)?;

        // Everything outside the expression is dropped or moved, a comment with it.
        if hir
            .comment_ranges()
            .iter()
            .any(|comment| found.closure.contains_range(*comment))
        {
            return None;
        }
        // An arrow function's body runs as far as it can, so an operator after the closure would
        // move inside it: `function () {...} ?? $x`.
        let rest = open.text().get(usize::from(found.closure.end())..)?;
        let rest = rest.trim_start();
        if !(rest.is_empty() || rest.starts_with([',', ')', ']', ';', ':', '}'])) {
            return None;
        }

        let header = self.text_in(TextRange::new(found.closure.start(), found.body.start()))?;
        let statement = self.text_in(found.statement)?;
        // `?>` ends a statement too, and there is then no `;` to take off.
        let value = statement.get("return".len()..)?.strip_suffix(';')?.trim();
        Some(ArrowConversion {
            range: found.closure,
            text: format!("{} => {value}", arrow_header(header)?),
        })
    }
}

/// `function (...) use (...): T ` as `fn (...): T`, every other byte as it was.
fn arrow_header(header: &str) -> Option<String> {
    let keyword = keyword_at(header)?;
    let after = keyword + "function".len();
    let params = after + closing_paren(&header[after..])?;
    let mut tail = &header[params..];
    if let Some(clause) = tail
        .trim_start()
        .get(.."use".len())
        .filter(|word| word.eq_ignore_ascii_case("use"))
    {
        let used = tail.len() - tail.trim_start().len() + clause.len();
        tail = &tail[used + closing_paren(&tail[used..])?..];
    }
    let written = format!("{}fn{}{}", &header[..keyword], &header[after..params], tail);
    Some(written.trim_end().to_owned())
}

/// Where the `function` keyword is: past any attribute, whose strings may say the word too.
pub(crate) fn keyword_at(header: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (at, byte) in unquoted(header) {
        match byte {
            b'[' => depth += 1,
            b']' => depth = depth.saturating_sub(1),
            b'f' | b'F'
                if depth == 0
                    && header
                        .get(at..at + "function".len())
                        .is_some_and(|word| word.eq_ignore_ascii_case("function")) =>
            {
                return Some(at);
            }
            _ => {}
        }
    }
    None
}

/// The length of `text` up to and including the `)` closing its first `(`.
fn closing_paren(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (at, byte) in unquoted(text) {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The bytes of `text` that stand outside every quoted string.
fn unquoted(text: &str) -> impl Iterator<Item = (usize, u8)> {
    let mut quote = None;
    let mut escaped = false;
    text.bytes()
        .enumerate()
        .filter(move |&(_, byte)| match quote {
            Some(open) => {
                if !escaped && byte == open {
                    quote = None;
                }
                escaped = !escaped && byte == b'\\';
                false
            }
            None if byte == b'\'' || byte == b'"' => {
                quote = Some(byte);
                false
            }
            None => true,
        })
}
