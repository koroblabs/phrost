//! A file that is a table of messages, where a word beside a key called `password` is a label.
//!
//! A translation catalog names every field of every form in its language, so `'password' =>
//! 'Passwort'` is a label and `'user_api_token' => 'API-Token'` is a column heading. Neither value
//! can be told from a weak password by looking at it -- `'Passwort'` is a word, and so is a test
//! fixture's `'marigold'` -- but the file they sit in can be: it is nothing but `return [...]` of
//! string literals, and most of them are sentences. Measured on one Laravel application, 30 of the
//! 41 `no-literal-password` findings left after the value rules were catalog entries in a language
//! whose word for password is ASCII.
//!
//! The file only ever excuses a *message* -- a word, or a sentence mostly outside ASCII. A settings
//! file can return nothing but strings, most of them with spaces -- a sender's name, a subject
//! line -- and a `'Ledger2026!'` beside them is a password whatever its neighbours are, so a value
//! with a digit or a symbol in ASCII text is judged on its own. The caller asks this only of a
//! value that reads as a message.

use mago_syntax::cst::{ArrayElement, Expression, Literal, Program, Statement};

/// Strings counted while reading a catalog's array.
#[derive(Default)]
pub(super) struct MessageCatalog {
    strings: usize,
    prose: usize,
}

impl MessageCatalog {
    /// Whether the whole file is one returned array of strings, most of them prose.
    pub(super) fn is(program: &Program<'_>) -> bool {
        let mut returned = None;
        for statement in program.statements.iter() {
            match statement {
                Statement::OpeningTag(_)
                | Statement::ClosingTag(_)
                | Statement::Inline(_)
                | Statement::Declare(_)
                | Statement::Noop(_) => {}
                Statement::Return(r#return) if returned.is_none() => match r#return.value {
                    Some(value) => returned = Some(value),
                    None => return false,
                },
                _ => return false,
            }
        }
        let Some(value) = returned else {
            return false;
        };
        let mut catalog = Self::default();
        catalog.read(value) && catalog.strings >= 2 && catalog.prose * 2 > catalog.strings
    }

    /// Counts the strings under `value`, and answers whether everything there is a string or an
    /// array of them.
    fn read(&mut self, value: &Expression<'_>) -> bool {
        match value {
            Expression::Parenthesized(inner) => self.read(inner.expression),
            Expression::Array(array) => array.elements.iter().all(|one| self.element(one)),
            Expression::LegacyArray(array) => array.elements.iter().all(|one| self.element(one)),
            Expression::Literal(Literal::String(string)) => {
                let text = string.value.unwrap_or(string.raw);
                self.strings += 1;
                // A sentence has a space, and a sentence in a script that writes none is not ASCII.
                if text
                    .iter()
                    .any(|byte| byte.is_ascii_whitespace() || !byte.is_ascii())
                {
                    self.prose += 1;
                }
                true
            }
            _ => false,
        }
    }

    fn element(&mut self, element: &ArrayElement<'_>) -> bool {
        match element {
            ArrayElement::KeyValue(pair) => self.read(pair.value),
            ArrayElement::Value(one) => self.read(one.value),
            ArrayElement::Variadic(_) | ArrayElement::Missing(_) => false,
        }
    }
}
