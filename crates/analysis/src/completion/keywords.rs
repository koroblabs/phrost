//! The words of the language, where a statement may start.

use phrost_model::SymbolKind;

use phrost_model::starts_with_ignoring_case;

use super::CompletionItem;

/// The words that can start a PHP statement.
///
/// One list rather than one per place, because telling a class body from a function body lexically
/// means finding the nearest unmatched `{` and reading what came before it -- and the cost of
/// getting it wrong is one row a person filters out with the next letter. Case-insensitive, as PHP
/// is: `RETURN` is a return.
///
/// Only the words that *start* something. `as`, `insteadof` and the operators are written inside a
/// statement, where this list is not offered at all.
const STATEMENT_KEYWORDS: &[&str] = &[
    "abstract",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "declare",
    "default",
    "do",
    "echo",
    "else",
    "elseif",
    "enum",
    "final",
    "finally",
    "for",
    "foreach",
    "function",
    "global",
    "goto",
    "if",
    "include",
    "interface",
    "namespace",
    "print",
    "private",
    "protected",
    "public",
    "readonly",
    "require",
    "return",
    "static",
    "switch",
    "throw",
    "trait",
    "try",
    "unset",
    "use",
    "var",
    "while",
    "yield",
];

/// Keywords matching what has been typed, where a statement may start.
pub(super) fn keywords(prefix: &str) -> Vec<CompletionItem> {
    items(STATEMENT_KEYWORDS.iter().copied(), prefix)
}

/// The words that are values, or that begin one, where an expression goes.
///
/// `null`, `true` and `false` are constants PHP reads without regard to case, and a project writes
/// them one way throughout -- Drupal's standard wants `NULL` -- so the case follows the first
/// letter typed: `NU` is on its way to `NULL` and `nu` to `null`. The rest are keywords that open an
/// expression; `throw` has been one since PHP 8.0, written after a `??`.
const VALUE_KEYWORDS: &[&str] = &["null", "true", "false"];
const EXPRESSION_KEYWORDS: &[&str] = &[
    "array", "clone", "empty", "fn", "function", "isset", "match", "new", "throw",
];

/// `null`, `true` and `false`, once a letter is typed: values, typed far more often than any class
/// whose name begins the same way, and so ahead of the names. Nothing for an empty prefix, where
/// three words in front of every list would be noise.
pub(super) fn value_keywords(prefix: &str) -> Vec<CompletionItem> {
    let Some(first) = prefix.chars().next() else {
        return Vec::new();
    };
    let words = VALUE_KEYWORDS
        .iter()
        .map(|word| match first.is_uppercase() {
            true => word.to_ascii_uppercase(),
            false => (*word).to_owned(),
        })
        .collect::<Vec<_>>();
    items(words.iter().map(String::as_str), prefix)
}

/// The keywords an expression may begin with, and inside a class the classes it names relatively
/// -- `self::LIMIT`, `static::create()`, `parent::__construct()`. Nothing for an empty prefix.
pub(super) fn expression_keywords(prefix: &str, relative: Relative) -> Vec<CompletionItem> {
    if prefix.is_empty() {
        return Vec::new();
    }
    let mut found = items(EXPRESSION_KEYWORDS.iter().copied(), prefix);
    found.extend(relative_keywords(prefix, relative));
    found
}

/// Which relative class names the place the cursor is in can write.
#[derive(Clone, Copy)]
pub(super) struct Relative {
    /// Inside a class-like body, where `self` and `static` name it.
    pub(super) in_class: bool,
    /// And it extends a class, so `parent` names one.
    pub(super) has_parent: bool,
}

/// `self`, `static` and `parent`, where the cursor is inside a class that has each. Outside a class
/// every one of them is a fatal error, and `parent` in a class that extends nothing is one too.
pub(super) fn relative_keywords(prefix: &str, relative: Relative) -> Vec<CompletionItem> {
    let words: &[&str] = match (relative.in_class, relative.has_parent) {
        (false, _) => &[],
        (true, false) => &["self", "static"],
        (true, true) => &["self", "static", "parent"],
    };
    items(words.iter().copied(), prefix)
}

fn items<'w>(words: impl Iterator<Item = &'w str>, prefix: &str) -> Vec<CompletionItem> {
    words
        .filter(|word| starts_with_ignoring_case(word, prefix))
        .map(|word| CompletionItem {
            demoted: false,
            deprecated: false,
            label: word.to_owned(),
            kind: SymbolKind::Keyword,
            // Nothing to say about a keyword that the word does not already say.
            detail: None,
            describe: None,
            insert: None,
            call: None,
            import: None,
        })
        .collect()
}
