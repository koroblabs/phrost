//! Reading a fully-qualified PHP name as text.
//!
//! Splitting on `\` is not worth a type, but it is worth one implementation: three layers were
//! doing it, and a fourth would eventually disagree about a leading separator or an empty segment.

/// The last segment of a fully-qualified name.
///
/// What a person types, and therefore what completion matches against: nobody types
/// `Drupal\Core\Entity\` before the name they are after.
pub fn short_name(fqn: &str) -> &str {
    match fqn.rsplit_once('\\') {
        Some((_, short)) => short,
        None => fqn,
    }
}

/// The namespace part of a fully-qualified name, or `None` when it is in the global namespace.
pub fn namespace_of(fqn: &str) -> Option<&str> {
    fqn.rsplit_once('\\').map(|(namespace, _)| namespace)
}

/// The prefix lowering gives the class an anonymous `new class { ... }` declares.
///
/// One constant rather than a spelling in each reader: the name is synthesised, and every layer
/// that has to tell a written name from a synthesised one asks here.
pub const ANONYMOUS_CLASS_PREFIX: &str = "class@anonymous#";

/// Whether a name is one lowering synthesised for an anonymous class.
///
/// Compared against the short name as well as the qualified one, because the class is claimed in
/// whatever namespace it was written in and both spellings reach readers.
///
/// Without the prefix's trailing `#`, so that a name already run through [`display_class_name`]
/// still answers yes: an outline hands a reader `class@anonymous` and a caller asking this of what
/// the outline gave it was told no. `@` is not a character PHP allows in an identifier, so nothing
/// a project declares can be mistaken for one.
pub fn is_anonymous_class_name(path: &str) -> bool {
    let synthesised = ANONYMOUS_CLASS_PREFIX.trim_end_matches('#');
    path.rsplit('\\')
        .next()
        .is_some_and(|short| short.starts_with(synthesised))
}

/// The name of an anonymous class as a person should read it.
///
/// The synthesised name carries the offset its `class` keyword sits at, which is what makes it
/// unique and deterministic -- and which means nothing to a reader. PHP's own errors say
/// `class@anonymous`, so reports and hovers do too; the offset stays in the index, where telling
/// two of them apart is the whole point.
pub fn display_class_name(path: &str) -> &str {
    match path.rfind(ANONYMOUS_CLASS_PREFIX) {
        Some(at) => &path[..at + ANONYMOUS_CLASS_PREFIX.len() - 1],
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_qualified_name_splits_at_the_last_separator() {
        assert_eq!(short_name("Drupal\\Core\\Entity\\Node"), "Node");
        assert_eq!(
            namespace_of("Drupal\\Core\\Entity\\Node"),
            Some("Drupal\\Core\\Entity")
        );
    }

    #[test]
    fn a_global_name_is_its_own_short_name() {
        assert_eq!(short_name("Drupal"), "Drupal");
        assert_eq!(namespace_of("Drupal"), None);
    }

    #[test]
    fn a_leading_separator_is_not_stripped_here() {
        // Callers store paths without one; this does not silently repair a caller that does not,
        // because a name that arrives with a separator is a bug worth seeing rather than hiding.
        assert_eq!(short_name("\\Drupal"), "Drupal");
        assert_eq!(namespace_of("\\Drupal"), Some(""));
    }
}
