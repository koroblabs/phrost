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

/// `int-mask<...>` as a test: true when every bit the call set is one the mask names.
///
/// `json_encode()` cannot fail once `JSON_THROW_ON_ERROR` is among its flags, whatever is beside it,
/// and a test against a number asks for that flag alone -- so `JSON_THROW_ON_ERROR |
/// JSON_PRETTY_PRINT`, which is how Symfony writes it, read as a call that may fail. The stub asks
/// the other way round: flags that are all among the rest may fail.
#[test]
fn a_mask_asks_whether_every_flag_a_call_set_is_among_its_own() {
    check_view(
        r#"
//- /stubs/json.php  stub
<?php
const JSON_HEX_TAG = 1;
const JSON_PRETTY_PRINT = 128;
const JSON_UNESCAPED_SLASHES = 64;
const JSON_THROW_ON_ERROR = 4194304;
/**
 * @return ($flags is int-mask<JSON_HEX_TAG, JSON_PRETTY_PRINT, JSON_UNESCAPED_SLASHES> ? non-empty-string|false : non-empty-string)
 */
function json_encode(mixed $value, int $flags = 0, int $depth = 512): string|false {}

//- /src/Runner.php
<?php
namespace App;

class Runner
{
    public function go(array $data, int $flags): void
    {
        $p@plain@lain = json_encode($data);
        $t@throws@hrows = json_encode($data, JSON_THROW_ON_ERROR);
        $b@beside@eside = json_encode($data, JSON_THROW_ON_ERROR | JSON_PRETTY_PRINT);
        $r@rest@est = json_encode($data, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES);
        $n@number@umber = json_encode($data, 4194305);
        $u@unknown@nknown = json_encode($data, $flags);
    }
}
"#,
        &[
            Query::variable_type("no flags: 0 sets no bit, so it is in the mask", "plain"),
            Query::variable_type("the one flag outside the mask", "throws"),
            Query::variable_type("that flag beside one inside it", "beside"),
            Query::variable_type("flags all inside the mask", "rest"),
            Query::variable_type(
                "digits past 15 are not kept, so nothing is settled",
                "number",
            ),
            Query::variable_type("a variable settles nothing", "unknown"),
        ],
        expect![[r#"
            no flags: 0 sets no bit, so it is in the mask
            - non-empty-string|false
            the one flag outside the mask
            - non-empty-string
            that flag beside one inside it
            - non-empty-string
            flags all inside the mask
            - non-empty-string|false
            digits past 15 are not kept, so nothing is settled
            - non-empty-string|false
            a variable settles nothing
            - non-empty-string|false
        "#]],
    );
}
