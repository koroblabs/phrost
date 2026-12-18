//! A conditional return type that tests a number against a *union* of them, and a call that writes
//! the flags as constants joined by `|`.
//!
//! `preg_split()` is the shape: `($flags is 1|3 ? list<non-empty-string>|false : ...)`, where `1`
//! is `PREG_SPLIT_NO_EMPTY` alone and `3` is the same flag with `PREG_SPLIT_DELIM_CAPTURE` beside
//! it. Read as one test, a union of numbers was no test at all and the whole chain fell back to the
//! union of its branches. And the call writes `PREG_SPLIT_NO_EMPTY | PREG_SPLIT_DELIM_CAPTURE`,
//! which was no literal at all.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn flags_joined_by_a_bar_settle_a_test_against_a_union_of_numbers() {
    check_view(
        r#"
//- /stubs/pcre.php  stub
<?php
const PREG_SPLIT_NO_EMPTY = 1;
const PREG_SPLIT_DELIM_CAPTURE = 2;
const PREG_SPLIT_OFFSET_CAPTURE = 4;
/**
 * @return (
 *     $flags is 5|7 ? list<array{non-empty-string, int}>|false : (
 *     $flags is 4|6 ? non-empty-list<array{string, int}>|false : (
 *     $flags is 1|3 ? list<non-empty-string>|false :
 *     non-empty-list<string>|false
 * )))
 */
function preg_split(string $pattern, string $subject, int $limit = -1, int $flags = 0): array|false {}

//- /src/Runner.php
<?php
namespace App;

class Runner
{
    public function go(string $text, int $flags): void
    {
        $o@one@ne = preg_split('/,/', $text, -1, PREG_SPLIT_NO_EMPTY);
        $b@both@oth = preg_split('/,/', $text, -1, PREG_SPLIT_NO_EMPTY | PREG_SPLIT_DELIM_CAPTURE);
        $n@numbers@umbers = preg_split('/,/', $text, -1, 1 | 4);
        $p@paren@aren = preg_split('/,/', $text, -1, (PREG_SPLIT_OFFSET_CAPTURE | PREG_SPLIT_DELIM_CAPTURE));
        $d@default@efault = preg_split('/,/', $text);
        $u@unknown@nknown = preg_split('/,/', $text, -1, $flags | PREG_SPLIT_NO_EMPTY);
    }
}
"#,
        &[
            Query::variable_type("one constant, the first number of a union", "one"),
            Query::variable_type("two constants, the second number of a union", "both"),
            Query::variable_type("numbers joined by a bar", "numbers"),
            Query::variable_type("constants in parentheses", "paren"),
            Query::variable_type("the default, 0, which no link names", "default"),
            Query::variable_type("a bar with a variable in it settles nothing", "unknown"),
        ],
        expect![[r#"
            one constant, the first number of a union
            - array<int, non-empty-string>|false
            two constants, the second number of a union
            - array<int, non-empty-string>|false
            numbers joined by a bar
            - array<int, array{0: non-empty-string, 1: int}>|false
            constants in parentheses
            - non-empty-array<int, array{0: string, 1: int}>|false
            the default, 0, which no link names
            - non-empty-array<int, string>|false
            a bar with a variable in it settles nothing
            - array<int, array{0: non-empty-string, 1: int}>|false|non-empty-array<int, array{0: string, 1: int}>|array<int, string>
        "#]],
    );
}
