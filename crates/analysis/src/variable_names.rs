//! What a variable is called after the thing it holds: a getter, a class, a constant.

use phrost_model::short_name;

/// `App\OrderInterface` as `order`.
pub(crate) fn named_for(class: &str) -> Option<String> {
    let name = short_name(class);
    let name = lowered(name.strip_suffix("Interface").unwrap_or(name));
    is_a_name(&name).then_some(name)
}

/// `getOrders` as `orders`: without the words that say how a value is reached rather than what it
/// is. Nothing for `find`, which says only that.
pub(crate) fn without_its_verb(name: &str) -> Option<String> {
    const VERBS: [&str; 9] = [
        "get", "fetch", "find", "load", "read", "all", "create", "first", "last",
    ];
    if VERBS.contains(&name) {
        return None;
    }
    let what = VERBS
        .iter()
        .filter_map(|verb| name.strip_prefix(verb))
        .find(|rest| rest.starts_with(|ch: char| ch.is_ascii_uppercase()));
    Some(lowered(what.unwrap_or(name)))
}

/// A name as a variable begins: `Order` as `order`, and `RBPReasons` as `rbpReasons`.
pub(crate) fn lowered(name: &str) -> String {
    let capitals = name.chars().take_while(char::is_ascii_uppercase).count();
    // The last capital of several begins the next word, unless nothing follows it.
    let first_word = match capitals {
        0 | 1 => capitals,
        all if all == name.len() => all,
        several => several - 1,
    };
    name[..first_word].to_ascii_lowercase() + &name[first_word..]
}

/// `ALLOWED_PREFIXES` as `allowedPrefixes`; a constant written any other way as it is.
pub(crate) fn camel(constant: &str) -> String {
    if constant.chars().any(|ch| ch.is_ascii_lowercase()) {
        return lowered(constant);
    }
    let mut out = String::new();
    for word in constant.split('_').filter(|word| !word.is_empty()) {
        let word = word.to_ascii_lowercase();
        match out.is_empty() {
            true => out.push_str(&word),
            false => {
                out.push_str(&word[..1].to_ascii_uppercase());
                out.push_str(&word[1..]);
            }
        }
    }
    out
}

/// Whether PHP takes it as a variable's name. An array's key need not be one, and an anonymous
/// class's is not.
pub(crate) fn is_a_name(name: &str) -> bool {
    name.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}
