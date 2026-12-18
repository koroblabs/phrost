//! `@psalm-assert true $value`: a value of a kind, not a kind, so it was neither read the way
//! `@assert bool` is nor as a class -- and the tag was dropped, leaving the `bool` it narrows.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn an_assertion_of_true_or_false_is_that_value() {
    check_view(
        r#"
//- /src/a.php
<?php
/** @psalm-assert true $value */
function assertTrue(bool $value): void {}
/** @phpstan-assert !true $value */
function assertNotTrue(bool $value): void {}
function example(bool $a, bool $b): void {
    assertTrue($a);
    $x@true@ = $a;
    assertNotTrue($b);
    $y@nottrue@ = $b;
}
"#,
        &[
            Query::variable_type("asserted true", "true"),
            Query::variable_type("asserted not true", "nottrue"),
        ],
        expect![[r#"
            asserted true
            - true
            asserted not true
            - false
        "#]],
    );
}
