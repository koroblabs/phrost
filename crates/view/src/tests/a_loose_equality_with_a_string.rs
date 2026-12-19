//! A loose equality with a string literal that held leaves only what can equal that string.
//!
//! On PHP 8 a number meets a string that spells none as a string, so `5 == 'foo'` is false; null,
//! `false` and an array never equal a non-empty string either. So `$key == 'foo'` on a `string|int`
//! is the string, which the typing-conformance suite asks of every engine. Against a string that
//! spells a number only null goes, and `false` with it unless the string is `'0'`.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_loose_equality_with_a_string_leaves_what_can_equal_it() {
    check_view(
        r#"
//- /src/a.php
<?php
function f(string|int $key, int|string|null $n, int|false|string $z, mixed $m): void {
    if ($key == 'foo') { $a@words@ = $key; }
    if ($n == '1') { $b@number@ = $n; }
    if ($z == '0') { $c@zero@ = $z; }
    if ('foo' == $n) { $d@mirrored@ = $n; }
    if ($m == 'foo') { $e@mixed@ = $m; }
    if ($key != 'foo') { } else { $f@negated@ = $key; }
    if ($key == 'foo') { } else { $g@failed@ = $key; }
}
"#,
        &[
            Query::variable_type("a string that spells no number", "words"),
            Query::variable_type("a string that spells one", "number"),
            Query::variable_type("the falsy string", "zero"),
            Query::variable_type("the literal on the left", "mirrored"),
            Query::variable_type("mixed", "mixed"),
            Query::variable_type("the else of !=", "negated"),
            Query::variable_type("the else of ==", "failed"),
        ],
        expect![[r#"
            a string that spells no number
            - string
            a string that spells one
            - int|string
            the falsy string
            - int|false|string
            the literal on the left
            - string
            mixed
            - mixed
            the else of !=
            - string
            the else of ==
            - string|int
        "#]],
    );
}
