//! A credential-shaped value in a test that a person typed as a label rather than generated.
//!
//! On one real project every `no-literal-password` finding left was in a test, and every one was a
//! name for the value instead of the value: `'password' => 'api-secret'`, `'token' =>
//! 'webhook-token'`, `'secret' => 'aws-secret'`, `'password' => 'svc-pass'`. A test needs *a*
//! credential to hand the code it tests, and writes down what it is for.
//!
//! The rule is not switched off in tests, and that is deliberate. A test is committed like any
//! other file, and the way a real key reaches a repository is very often a test: somebody pastes a
//! working key into an integration test to see it pass. So in a test the value is still read, and
//! only one shape is let through -- what a person types as words. A value that looks generated
//! stays reported there as everywhere: `'AKIAIOSFODNN7EXAMPLE'`, `'sk_live_4eC39HqLyjWDarjtT1zdp7dc'`,
//! `'5f4dcc3b5aa765d61d8327deb882cf99'`, and `'Password$123'`, which is a password a test signs in
//! with and is as much a password there as anywhere.

/// Values in a test file that are labels, not credentials.
pub(super) struct TestFixture;

impl TestFixture {
    /// How long a run of lowercase letters and digits may be before it reads as generated: a hex
    /// digest or a random token is 16 characters or more, a label with a number in it is less.
    const GENERATED_FROM: usize = 16;

    /// Whether the file is a test: under a `tests` or `test` directory in either case -- Symfony
    /// writes `Tests/`, and its fixtures there are not `*Test.php` -- or a `*Test.php` class,
    /// PHPUnit's naming, which Drupal, Laravel and Symfony all keep.
    pub(super) fn is_a_test(path: &str) -> bool {
        let path = path.replace('\\', "/");
        path.split('/').any(|segment| {
            segment.eq_ignore_ascii_case("tests") || segment.eq_ignore_ascii_case("test")
        }) || path.ends_with("Test.php")
    }

    /// Whether `value` is written the way a person writes a name for something: lowercase letters
    /// and digits with `-`, `_` or `.` between words -- `'client-secret-12345'`, `'svc-pass'`,
    /// `'1234'` -- or a JSON document whose credentials are all such labels.
    ///
    /// No uppercase and no other symbol, because those are what a generated secret and a chosen
    /// password both have and a label does not. And a long value is generated when one of its words
    /// mixes letters and digits: a hex digest is one such word, a UUID five, while a label's words
    /// are each a word or a number.
    pub(super) fn is_a_label(value: &str) -> bool {
        if let Some(document) = Self::json_object(value) {
            return Self::credentials_are_labels(&document);
        }
        let typed = value.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '-' | '_' | '.')
        });
        let mixed_word = value.split(['-', '_', '.']).any(|word| {
            word.chars().any(|character| character.is_ascii_digit())
                && word.chars().any(|character| character.is_ascii_lowercase())
        });
        typed && !(mixed_word && value.len() >= Self::GENERATED_FROM)
    }

    /// The value as a JSON object, when it is one: a test that stores a credentials document
    /// writes it whole, `'{"username":"svc","password":"old-pass"}'`.
    fn json_object(value: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
        if !value.trim_start().starts_with('{') {
            return None;
        }
        match serde_json::from_str(value).ok()? {
            serde_json::Value::Object(object) => Some(object),
            _ => None,
        }
    }

    /// Whether every string under a credential's name in the document, at any depth, is a label.
    /// The names are the ones the rule itself goes by; anything else in the document -- a user
    /// name, a timestamp -- is not what it is about.
    fn credentials_are_labels(document: &serde_json::Map<String, serde_json::Value>) -> bool {
        document.iter().all(|(name, value)| match value {
            serde_json::Value::Object(inner) => Self::credentials_are_labels(inner),
            serde_json::Value::String(text) if Self::names_a_credential(name) => {
                Self::is_a_label(text)
            }
            _ => true,
        })
    }

    fn names_a_credential(name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        ["pass", "secret", "token", "key"]
            .iter()
            .any(|word| name.contains(word))
    }
}
