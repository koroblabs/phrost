//! A record joined with a bare `array`, and with another record.
//!
//! A record is a fourth spelling of `array` to `scalar_named`, which is right for what an operator
//! produces and wrong for a join: read as a repeat, the bare `array` went, and Symfony's
//! `if ($cmd instanceof Process) { $cmd = [$cmd]; }` read as only ever holding that one element --
//! the more specific of the two claims, and the one the code does not make. Two records are two
//! different arrays, and both stay.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_bare_array_outlives_a_record_beside_it_and_two_records_both_stay() {
    check_view(
        r#"
//- /src/a.php
<?php
class Pen {}

function wider(array $cmd, bool $c): void
{
    if ($c) {
        $cmd = [new Pen()];
    }
    $cm@wider@d;
}

function two(bool $c): void
{
    $row = ['a' => 1];
    if ($c) {
        $row = ['b' => 'x'];
    }
    $ro@two@w;
}
"#,
        &[
            Query::variable_type("a bare array beside a record", "wider"),
            Query::variable_type("two records", "two"),
        ],
        expect![[r#"
            a bare array beside a record
            - array
            two records
            - array{b: non-falsy-string}|array{a: int}
        "#]],
    );
}
