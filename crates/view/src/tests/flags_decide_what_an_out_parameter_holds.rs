//! A conditional `@param-out`, settled by the arguments the call wrote beside the out-parameter.
//!
//! `preg_match()` leaves strings in `$matches`, offset pairs under `PREG_OFFSET_CAPTURE`, and
//! nulls beside strings under `PREG_UNMATCHED_AS_NULL`; the stub says so with the chain of tests a
//! conditional return is written with. Read as a plain type, the tag was the union of its branches
//! and every `$m[1]` was a string *or* a pair.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn the_flags_a_call_passes_pick_what_the_out_parameter_holds() {
    check_view(
        r#"
//- /stubs/pcre.php  stub
<?php
const PREG_PATTERN_ORDER = 1;
const PREG_SET_ORDER = 2;
const PREG_OFFSET_CAPTURE = 256;
const PREG_UNMATCHED_AS_NULL = 512;
/**
 * @param-out (
 *     $flags is 256 ? array<array{string, int<-1, max>}> : (
 *     $flags is 512 ? array<null|string> : (
 *     $flags is 768 ? array<array{null|string, int<-1, max>}> :
 *     array<string>
 * ))) $matches
 *
 * @return 0|1|false
 */
function preg_match(string $pattern, string $subject, &$matches = [], int $flags = 0, int $offset = 0): int|false {}

/**
 * @param-out (
 *     $flags is 0|1 ? array<list<string>> : (
 *     $flags is 2 ? list<array<string>> : (
 *     $flags is 256|257 ? array<list<array{string, int<-1, max>}>> :
 *     array<array<mixed>>
 * ))) $matches
 *
 * @return non-negative-int|false
 */
function preg_match_all(string $pattern, string $subject, &$matches = null, int $flags = 0, int $offset = 0): int|false {}

//- /src/Runner.php
<?php
namespace App;

class Runner
{
    public function go(string $text, int $flags): void
    {
        if (preg_match('/a/', $text, $plain)) {
            $p@plain@lain;
        }
        preg_match('/a/', $text, $offsets, PREG_OFFSET_CAPTURE);
        $o@offsets@ffsets;
        preg_match('/a/', $text, $both, PREG_OFFSET_CAPTURE | PREG_UNMATCHED_AS_NULL);
        $b@both@oth;
        preg_match('/a/', $text, $unknown, $flags);
        $u@unknown@nknown;
        preg_match_all('/a/', $text, $all);
        $a@all@ll;
        preg_match_all('/a/', $text, $sets, PREG_SET_ORDER);
        $s@sets@ets;
        preg_match_all('/a/', $text, $pairs, PREG_PATTERN_ORDER | PREG_OFFSET_CAPTURE);
        $p@pairs@airs;
    }
}
"#,
        &[
            Query::variable_type(
                "no flags and a written pattern: the groups it captures",
                "plain",
            ),
            Query::variable_type("one constant", "offsets"),
            Query::variable_type("two constants joined by a bar", "both"),
            Query::variable_type("a variable settles nothing", "unknown"),
            Query::variable_type("match all with no flags: 0 of a union of numbers", "all"),
            Query::variable_type("match all by set", "sets"),
            Query::variable_type("match all, 257 of a union of numbers", "pairs"),
        ],
        expect![[r#"
            no flags and a written pattern: the groups it captures
            - array{0: string}
            one constant
            - array<array{0: string, 1: int}>
            two constants joined by a bar
            - array<array{0: string|null, 1: int}>
            a variable settles nothing
            - array<array{0: string, 1: int}>|array<?string>|array<array{0: string|null, 1: int}>|string[]
            match all with no flags: 0 of a union of numbers
            - array<int, string>[]
            match all by set
            - array<int, string[]>
            match all, 257 of a union of numbers
            - array<int, array{0: string, 1: int}>[]
        "#]],
    );
}
