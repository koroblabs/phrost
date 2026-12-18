//! A strict identity against a string or a number names the value's kind on the branch it holds:
//! `$key === 'draft'` is a string whatever `$key` was declared as, and `$n === 5` an int.
//!
//! It only took the null away before, so `string|int` stayed `string|int` inside the branch. The
//! loose `==` is left alone: `'5' == 5` holds, and whether a string literal is numeric is text the
//! body does not keep.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn an_identity_against_a_literal_names_its_kind() {
    check_view(
        r#"
//- /src/a.php
<?php
function f(string|int $k, mixed $m, int|string|null $n, ?string $s): void {
    if ($k === 'foo') {
        $a@string@ = $k;
    }
    if ('foo' === $m) {
        $b@mixed@ = $m;
    }
    if ($n === 5) {
        $c@int@ = $n;
    }
    if ($k !== 'foo') {
        return;
    }
    $d@after@ = $k;
    if ($s == 'foo') {
        $e@loose@ = $s;
    }
}
"#,
        &[
            Query::variable_type("a string literal", "string"),
            Query::variable_type(
                "a literal on the left; a mixed stays as is_string() leaves it",
                "mixed",
            ),
            Query::variable_type("an int literal", "int"),
            Query::variable_type("past the else of !==", "after"),
            Query::variable_type("a loose comparison, untouched", "loose"),
        ],
        expect![[r#"
            a string literal
            - string
            a literal on the left; a mixed stays as is_string() leaves it
            - mixed
            an int literal
            - int
            past the else of !==
            - string
            a loose comparison, untouched
            - ?string
        "#]],
    );
}
