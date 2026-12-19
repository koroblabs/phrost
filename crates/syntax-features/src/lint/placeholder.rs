//! Values beside a credential's name that are not a credential: a placeholder, an entity tag, and a
//! password's hash.
//!
//! Measured on one Laravel application, 27 `no-literal-password` findings, and nine of them were
//! one of these three -- an API key of `'api_key'` or `'test'` set for a test, a CardDAV sync token
//! written `'"00001-abcd1"'`, and the framework's default factory storing a bcrypt hash. The rest
//! were literal passwords a test signs in with, which is what the rule is about and stays reported:
//! `'Password$123'` is a password in a fixture exactly as it would be anywhere else.

/// One value, beside the name it was written under.
pub(super) struct Placeholder;

impl Placeholder {
    /// Words that name what goes in the slot rather than being it. Only whole values: a password
    /// that merely *contains* one of them -- `'Password123!'` -- is a weak password, not a label.
    const WORDS: &'static [&'static str] = &[
        "test",
        "testing",
        "secret",
        "token",
        "password",
        "passwd",
        "api_key",
        "apikey",
        "api-key",
        "changeme",
        "change-me",
        "dummy",
        "example",
        "placeholder",
        "foobar",
        "xxxx",
    ];

    /// Whether `value`, written under `name`, is something other than a credential.
    pub(super) fn is(name: &str, value: &str) -> bool {
        Self::is_entity_tag(value)
            || Self::is_a_hash(value)
            || Self::names_its_slot(name, value.trim_matches('"'))
    }

    /// A placeholder word, or the last part of the name it stands under: `'monica.mapbox_api_key'
    /// => 'api_key'` says which setting this is.
    fn names_its_slot(name: &str, value: &str) -> bool {
        if Self::WORDS
            .iter()
            .any(|word| value.eq_ignore_ascii_case(word))
        {
            return true;
        }
        let (name, value) = (name.to_ascii_lowercase(), value.to_ascii_lowercase());
        name.strip_suffix(value.as_str())
            .is_some_and(|before| before.ends_with(['.', '_', '-']))
    }

    /// A quoted string inside the literal: `'"00001-abcd1"'`. HTTP writes an entity tag that way and
    /// WebDAV a sync token, and a credential is never quoted twice.
    fn is_entity_tag(value: &str) -> bool {
        value.len() > 2 && value.starts_with('"') && value.ends_with('"')
    }

    /// What `password_hash()` returns: a bcrypt or argon2 hash in the modular crypt format. Storing
    /// one is how a password is kept *out* of code, and a factory's default hash is in every new
    /// Laravel application.
    fn is_a_hash(value: &str) -> bool {
        let bcrypt = ["$2y$", "$2a$", "$2b$"].iter().any(|prefix| {
            value.strip_prefix(prefix).is_some_and(|rest| {
                let bytes = rest.as_bytes();
                rest.len() == 56 && bytes[..2].iter().all(u8::is_ascii_digit) && bytes[2] == b'$'
            })
        });
        let argon2 = ["$argon2i$", "$argon2id$", "$argon2d$"]
            .iter()
            .any(|prefix| value.starts_with(prefix) && value.matches('$').count() >= 5);
        bcrypt || argon2
    }
}
