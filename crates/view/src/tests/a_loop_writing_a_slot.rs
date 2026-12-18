//! A `foreach` whose target is a slot of a variable: `foreach ($lists as $into[])`.
//!
//! The loop writes one slot of `$into` per pass, so `$into` holds every element rather than being
//! one. Read as the element, a list of lists came out a list of what each list held -- found when
//! Symfony's `foreach ($event->getAttributes() as $class => $attributes[])` started resolving, and
//! `array_merge(...$attributes)` was reported for unpacking an `object`.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_slot_a_loop_writes_is_not_the_element() {
    check_view(
        r#"
//- /src/a.php
<?php
/** @param list<list<int>> $lists */
function go(array $lists): void {
    $into = [];
    foreach ($lists as $into[]) {
    }
    $v@value@alue = $into;
    $by = [];
    foreach ($lists as $by[] => $one) {
    }
    $k@key@ey = $by;
    foreach ($lists as $whole) {
    }
    $w@whole@hole = $whole;
}
"#,
        &[
            Query::variable_type("a slot the element is written to", "value"),
            Query::variable_type("a slot the key is written to", "key"),
            Query::variable_type("the element itself, as a control", "whole"),
        ],
        expect![[r#"
            a slot the element is written to
            - array
            a slot the key is written to
            - array
            the element itself, as a control
            - array<int, int>
        "#]],
    );
}
