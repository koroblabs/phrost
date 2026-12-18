//! A `switch` arm proves what reaching it took: its own `case` matched and every one above it did
//! not.
//!
//! `switch (true)` reads each `case` as a condition, the way `match (true)` reads its arms; any
//! other subject is compared with each value, so `switch ($x::class)` and `switch (get_class($x))`
//! tell classes apart the way `$x::class === Foo::class` does. An arm the one above falls into
//! proves nothing of its own, nor does an arm two labels lead into; a `default` has every `case`
//! failed, wherever it is written.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_switch_arm_proves_its_case_and_the_ones_above_failed() {
    check_view(
        r#"
//- /src/a.php
<?php
final class Foo {}
final class Bar {}
function example(Foo|Bar $x, ?string $s): void {
    switch ($x::class) {
        case Foo::class: $a@byclass@ = $x; break;
        case Bar::class: $b@second@ = $x; break;
    }
    switch (get_class($x)) {
        default: $c@default@ = $x; break;
        case Foo::class: $d@getclass@ = $x; break;
    }
    switch (true) {
        case $x instanceof Foo: $e@condition@ = $x;
        case $x instanceof Bar: $f@fallen@ = $x; break;
    }
    switch ($x::class) {
        case Foo::class:
        case Bar::class:
            $g@twolabels@ = $x;
    }
    switch (true) {
        case $s === null: break;
        default: $h@abovefailed@ = $s;
    }
}
"#,
        &[
            Query::variable_type("compared by class", "byclass"),
            Query::variable_type("the second case", "second"),
            Query::variable_type("default written first", "default"),
            Query::variable_type("get_class", "getclass"),
            Query::variable_type("switch true", "condition"),
            Query::variable_type("fallen into", "fallen"),
            Query::variable_type("two labels", "twolabels"),
            Query::variable_type("a case above failed", "abovefailed"),
        ],
        expect![[r#"
            compared by class
            - Foo
            the second case
            - Bar
            default written first
            - Bar
            get_class
            - Foo
            switch true
            - Foo
            fallen into
            - Foo|Bar
            two labels
            - Foo|Bar
            a case above failed
            - string
        "#]],
    );
}
