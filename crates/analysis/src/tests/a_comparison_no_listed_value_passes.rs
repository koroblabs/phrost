//! A strict comparison, or a `match` arm, whose literal none of the subject's listed values is --
//! asked for. The message renders what the subject is there, so these snapshots also pin the two
//! readers the check depends on: a three-value docblock beside a `string` hint, and an `||` of
//! identities that held.

use expect_test::expect;

use super::diagnostics::check_asked_for;

#[test]
fn a_literal_outside_the_listed_values_is_reported_and_one_a_kind_may_be_is_not() {
    // Reported: `=== 'up'` and `!== 'down'` against `'asc'|'desc'`, a repeat of a ruled-out value,
    // a `match` arm the arms above it left nothing for, `0` against a `positive-int`, and `'none'`
    // after an `||` that held for the other two. Quiet: a list beside an unstated `string`, a plain
    // `int`, a value the list holds, `'none'` where the `||` failed, and the `!==` side that held.
    check_asked_for(
        r#"
//- /src/Sorter.php
<?php
declare(strict_types=1);
namespace App;

final class Sorter
{
    /** @param 'asc'|'desc' $dir */
    public function order(string $dir): int
    {
        if ($dir === 'up') {
            return 1;
        }
        if ($dir !== 'down') {
            echo $dir;
        }
        if ($dir === 'asc') {
            return 2;
        }
        if ($dir === 'asc') {
            return 3;
        }
        return match ($dir) {
            'desc' => 4,
            'sideways' => 5,
        };
    }

    /** @param 'key'|'password'|'none' $method */
    public function auth(string $method): bool
    {
        if ('key' === $method || 'password' === $method) {
            return $method === 'none';
        }
        return $method === 'none';
    }

    /**
     * @param 'asc'|'desc'|string $loose
     * @param positive-int $page
     */
    public function wide(string $loose, int $count, int $page): bool
    {
        return $loose === 'up' || $count === -1 || $page === 3 || $page === 0;
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            10:13-10:26 warning [impossible-comparison] this is always false: the value is 'asc'|'desc' here, and never 'up'
            13:13-13:28 warning [impossible-comparison] this is always true: the value is 'asc'|'desc' here, and never 'down'
            19:13-19:27 warning [impossible-comparison] this is always false: the value is 'desc' here, and never 'asc'
            24:13-24:23 warning [impossible-comparison] this arm is never taken: the subject is 'desc' here, and never 'sideways'
            32:20-32:38 warning [impossible-comparison] this is always false: the value is 'key'|'password' here, and never 'none'
            43:67-43:78 warning [impossible-comparison] this is always false: the value is positive-int here, and never 0
        "#]],
    );
}
