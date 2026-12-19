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
    ///
    /// Not `secret`, `password`, `changeme` or `admin`: each is a default credential somebody
    /// really ships -- `'DB_PASSWORD' => 'secret'` is a framework's documented default -- and an
    /// independent review asked to refute the first version of this list named all of them.
    const WORDS: &'static [&'static str] = &[
        "test",
        "testing",
        "token",
        "api_key",
        "apikey",
        "api-key",
        "dummy",
        "example",
        "placeholder",
        "xxxx",
    ];

    /// Values that stay reported in every slot, even where one is also the tail of the name:
    /// `'jwt_secret' => 'secret'` and `'root_password' => 'root'` are weak secrets.
    const DEFAULTS: &'static [&'static str] = &[
        "secret", "password", "passwd", "changeme", "admin", "root", "pass",
    ];

    /// Whether `value`, written under `name`, is something other than a credential.
    pub(super) fn is(name: &str, value: &str) -> bool {
        Self::is_a_hash(value)
            || Self::is_entity_tag(name, value)
            || Self::names_its_slot(name, value)
    }

    /// A placeholder word, or the last part of the name it stands under: `'mail.api_key' =>
    /// 'api_key'` says which setting this is. Never under a password's own name, where a short word
    /// is exactly the weak password the rule exists for.
    fn names_its_slot(name: &str, value: &str) -> bool {
        let (name, value) = (name.to_ascii_lowercase(), value.to_ascii_lowercase());
        if name.contains("pass") || Self::DEFAULTS.contains(&value.as_str()) {
            return false;
        }
        Self::WORDS.contains(&value.as_str())
            || name
                .strip_suffix(value.as_str())
                .is_some_and(|before| before.ends_with(['.', '_', '-']))
    }

    /// A quoted string inside the literal, under a name that says it is a sync token or an entity
    /// tag: `'synctoken' => '"00001-abcd1"'`. WebDAV and HTTP write those quoted; a secret quoted
    /// the way a `.env` line quotes it -- `'db_password' => '"Tr0ub4dor&3xyz"'` -- stays reported,
    /// which is why the name decides rather than the quotes.
    fn is_entity_tag(name: &str, value: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let tagged = ["sync", "etag", "ctag"]
            .iter()
            .any(|word| name.contains(word));
        tagged
            && value.len() > 2
            && value.starts_with('"')
            && value.ends_with('"')
            && value[1..value.len() - 1]
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    }

    /// What `password_hash()` returns: a bcrypt or argon2 hash in the modular crypt format. Storing
    /// one is how a password is kept *out* of code, and a factory's default hash is in every new
    /// Laravel application.
    fn is_a_hash(value: &str) -> bool {
        const CRYPT: &[u8] = b"./ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        let bcrypt = ["$2y$", "$2a$", "$2b$"].iter().any(|prefix| {
            value.strip_prefix(prefix).is_some_and(|rest| {
                let bytes = rest.as_bytes();
                rest.len() == 56
                    && bytes[..2].iter().all(u8::is_ascii_digit)
                    && bytes[2] == b'$'
                    && bytes[3..].iter().all(|byte| CRYPT.contains(byte))
            })
        });
        let argon2 = ["$argon2i$", "$argon2id$", "$argon2d$"]
            .iter()
            .any(|prefix| {
                value.strip_prefix(prefix).is_some_and(|rest| {
                    let parts: Vec<&str> = rest.split('$').collect();
                    parts.len() == 4 && parts.iter().all(|part| !part.is_empty())
                })
            });
        bcrypt || argon2
    }
}
