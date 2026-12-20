//! What a message says was given, in the vocabulary of what was asked for.
//!
//! A value is typed as precisely as the code proves -- a literal `'Full taxes'` is a
//! `non-falsy-string`, and a narrowing needs to know it -- but a message comparing it against a
//! parameter declared `array<string, string>` is read by a person looking for the *difference*,
//! and `array<non-falsy-string, non-falsy-string>|array<int, non-falsy-string>` buries the one
//! that matters, the `int` key, under four words that do not. So when the declaration asks for no
//! refinement at all, the given side is written without its refinements too, and an operand that
//! then repeats a sibling is written once. A declaration that does ask for one -- `non-empty-string`
//! -- keeps the given side exact, because there the refinement may be the whole of the mismatch.
//!
//! PHPStan arrives at the same place by another road: it picks how much to say about the given
//! type by how much is needed to tell it from the accepted one.

use crate::view::IndexView;

/// Refinements of a scalar or a container, and the plain type each one refines.
///
/// The spellings a docblock can write as well as the two the type table interns, because a value
/// typed from a written tag renders the tag as it was written.
const REFINEMENTS: [(&str, &str); 19] = [
    ("non-empty-lowercase-string", "string"),
    ("non-empty-uppercase-string", "string"),
    ("non-empty-literal-string", "string"),
    ("non-empty-string", "string"),
    ("non-falsy-string", "string"),
    ("truthy-string", "string"),
    ("numeric-string", "string"),
    ("lowercase-string", "string"),
    ("uppercase-string", "string"),
    ("literal-string", "string"),
    ("callable-string", "string"),
    ("positive-int", "int"),
    ("negative-int", "int"),
    ("non-negative-int", "int"),
    ("non-positive-int", "int"),
    ("non-zero-int", "int"),
    ("non-empty-array", "array"),
    ("non-empty-list", "list"),
    ("int<", "int<"),
];

impl IndexView<'_> {
    /// `given` as a message comparing it against `declared` should write it. See the module docs.
    pub(crate) fn given_against(declared: &str, given: String) -> String {
        match Self::refinement_at(declared).is_some() || Self::names_a_value(declared) {
            true => given,
            false => Self::without_refinements(given),
        }
    }

    /// Whether a declared text names values rather than kinds -- a literal (`0|null`, `''`) or an
    /// empty shape (`array{}`) -- where a refinement on the given side can be the whole mismatch:
    /// `positive-int` against `0` is never `0`, and an `int` written in its place may be.
    fn names_a_value(declared: &str) -> bool {
        if declared.contains(['\'', '"']) || declared.contains("{}") {
            return true;
        }
        // A number standing as a word, unless it is a shape's key: `list{0: string}` names kinds.
        let bytes = declared.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            let word_before = at > 0
                && (bytes[at - 1].is_ascii_alphanumeric()
                    || bytes[at - 1] == b'_'
                    || bytes[at - 1] >= 0x80);
            if !bytes[at].is_ascii_digit() || word_before {
                at += 1;
                continue;
            }
            let digits = bytes[at..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            let after = &bytes[at + digits..];
            if !(after.starts_with(b":") || after.starts_with(b"?:")) {
                return true;
            }
            at += digits;
        }
        false
    }

    /// `text` with every refinement written as the plain type it refines, and an operand that then
    /// repeats a sibling written once.
    ///
    /// Public for the variable hover, which shows a type to a person rather than to a check: a
    /// local holding `'Full taxes'` is a `non-falsy-string` to the narrowing that needs it, and a
    /// `string` to whoever hovers it.
    pub fn without_refinements(given: String) -> String {
        let mut plain = String::with_capacity(given.len());
        let mut rest = given.as_str();
        while !rest.is_empty() {
            match Self::refinement_at(rest) {
                Some((at, written, refines)) => {
                    plain.push_str(&rest[..at]);
                    rest = &rest[at + written.len()..];
                    if written == "int<" {
                        // A range's bounds go with it: `int<1, max>` is an `int`.
                        plain.push_str("int");
                        rest = Self::past_closing_bracket(rest);
                    } else {
                        plain.push_str(refines);
                    }
                }
                None => {
                    plain.push_str(rest);
                    rest = "";
                }
            }
        }
        if plain == given {
            return given;
        }
        // The operand split does not know quotes, so a text holding a literal is left as rewritten
        // rather than cut inside one -- `'||'` must not lose a fragment to the dedupe.
        if plain.contains(['\'', '"']) {
            return plain;
        }
        let mut operands: Vec<String> = Vec::new();
        for operand in Self::top_level_operands(&plain) {
            if !operands.contains(&operand) {
                operands.push(operand);
            }
        }
        operands.join("|")
    }

    /// The first refinement written in `text` as a whole word, outside quotes: where it starts,
    /// how it is spelled, and what it refines.
    fn refinement_at(text: &str) -> Option<(usize, &'static str, &'static str)> {
        let bytes = text.as_bytes();
        let mut quote = None;
        for at in 0..bytes.len() {
            match (quote, bytes[at]) {
                (Some(open), byte) if byte == open => quote = None,
                (Some(_), _) => {}
                (None, byte @ (b'\'' | b'"')) => quote = Some(byte),
                (None, _) => {
                    // A word starts here only if what stands before it cannot be part of one --
                    // `class-string` must not read as a `string` refinement, nor `Foo\int<` as one.
                    // A byte past ASCII is part of a name too: PHP allows them in one, `Café`.
                    let starts = at == 0 || {
                        let before = bytes[at - 1];
                        !(before.is_ascii_alphanumeric()
                            || before >= 0x80
                            || matches!(before, b'_' | b'-' | b'\\'))
                    };
                    if !starts {
                        continue;
                    }
                    for (written, refines) in REFINEMENTS {
                        // By bytes: `at` may be inside a character past ASCII, where slicing the
                        // text would panic.
                        if bytes[at..].starts_with(written.as_bytes()) {
                            let after = bytes.get(at + written.len()).copied();
                            let ends = written.ends_with('<')
                                || !after.is_some_and(|byte| {
                                    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
                                });
                            if ends {
                                return Some((at, written, refines));
                            }
                        }
                    }
                }
            }
        }
        None
    }

    /// What follows the `>` that closes a bracket already opened, or nothing if it never closes.
    fn past_closing_bracket(text: &str) -> &str {
        let mut depth = 1_i32;
        for (at, byte) in text.bytes().enumerate() {
            match byte {
                b'<' => depth += 1,
                b'>' => {
                    depth -= 1;
                    if depth == 0 {
                        return &text[at + 1..];
                    }
                }
                _ => {}
            }
        }
        ""
    }
}

#[cfg(test)]
mod tests;
