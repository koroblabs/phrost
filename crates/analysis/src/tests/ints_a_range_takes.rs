//! `positive-int`, `int<1, 10>` and their kin, read as the ints they stand for.
//!
//! Each folded into `int` before, so a parameter documented as `positive-int` took a `0` and a `-1`
//! without a word -- the two values a reader of the declaration knows it refuses. A range is now
//! kept beside the `int` node the way a listed value is, so a literal outside it is refused and a
//! value nothing is known about is not: an `int` may well be positive, and PHPStan says nothing
//! there either.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_literal_outside_a_range_is_refused_and_one_inside_is_taken() {
    check(
        r#"
//- /src/Batch.php
<?php
declare(strict_types=1);
namespace App;

final class Batch
{
    /** @param positive-int $size */
    public function split(int $size): void {}

    /** @param int<0, 9> $digit */
    public function digit(int $digit): void {}

    /** @param non-negative-int $skip */
    public function after(int $skip): void {}

    public function plan(int $unknown): void
    {
        $this->split(4);
        $this->split(0);
        $this->split(-2);
        $this->split($unknown);
        $this->digit(9);
        $this->digit(10);
        $this->after(0);
        $this->after(-1);
    }
}
"#,
        expect![[r#"
            19:22-19:23 error [incompatible-argument] $size takes positive-int, and this is 0
            20:22-20:24 error [incompatible-argument] $size takes positive-int, and this is -2
            23:22-23:24 error [incompatible-argument] $digit takes int<0, 9>, and this is 10
            25:22-25:24 error [incompatible-argument] $skip takes non-negative-int, and this is -1
        "#]],
    );
}

#[test]
fn a_literal_returned_or_written_outside_a_range_is_that_value_in_the_message() {
    check(
        r#"
//- /src/Retry.php
<?php
declare(strict_types=1);
namespace App;

final class Retry
{
    /** @var int<1, 10> */
    public int $attempts = 3;

    /** @return positive-int */
    public function limit(): int
    {
        return 0;
    }

    public function reset(): void
    {
        $this->attempts = 11;
    }
}
"#,
        expect![[r#"
            13:16-13:17 error [incompatible-return] Cannot return 0 where positive-int is declared
            18:27-18:29 error [incompatible-assignment] App\Retry::$attempts takes int<1, 10>, and this is 11
        "#]],
    );
}
