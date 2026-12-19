//! A type predicate about a value nothing described.
//!
//! `if (is_array($payload))` on a `mixed` parameter is the commonest guard untyped data gets, and it
//! answered `mixed` inside the branch: the rule only took a declared union apart, and `mixed` has no
//! operands to keep. The guard is a true claim about the value whatever it was declared as, so the
//! branch holds the kind. A guard written *before* the predicate -- `'' !== $v && is_string($v)` --
//! had nothing to take away from `mixed` either, and is asked again once the kind is known.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_kind_test_names_what_a_mixed_value_is() {
    check_view(
        r#"
//- /src/a.php
<?php
function f(mixed $v): void {
    if (is_array($v)) {
        $a@array@ = $v;
    }
    if (is_object($v)) {
        $b@object@ = $v;
    }
    if (!is_string($v)) {
        return;
    }
    $c@after@ = $v;
}
function g(mixed $v): void {
    if ('' !== $v && is_string($v)) {
        $d@filled@ = $v;
    }
    if ($v && is_string($v)) {
        $e@truthy@ = $v;
    }
}
"#,
        &[
            Query::variable_type("is_array", "array"),
            Query::variable_type("is_object", "object"),
            Query::variable_type("past a leaving !is_string", "after"),
            Query::variable_type("an empty string ruled out first", "filled"),
            Query::variable_type("a truthiness test first", "truthy"),
        ],
        expect![[r#"
            is_array
            - array
            is_object
            - object
            past a leaving !is_string
            - string
            an empty string ruled out first
            - non-empty-string
            a truthiness test first
            - non-falsy-string
        "#]],
    );
}
