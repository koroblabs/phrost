//! A record read out of a class constant that is a table of records.
//!
//! `const BANDS = ['low' => ['label' => 'Low', 'weight' => 1], ...]` is how a lookup of rows is
//! written, and every row used to be the plain `array`: `self::BANDS[$band]['label']` said nothing,
//! and `foreach (self::PAIRS as [$name, $weight])` typed neither name.

use expect_test::expect;

use crate::tests::{Query, check};

const FIXTURE: &str = r#"
//- /src/Grades.php
<?php
namespace App;

final class Grades
{
    private const BANDS = [
        'low' => ['label' => 'Low', 'weight' => 1],
        'high' => ['label' => 'High', 'weight' => 4],
    ];
    private const PAIRS = [['north', 2], ['south', 3]];

    public function describe(string $band): void
    {
        $label@label@ = self::BANDS[$band]['label'];
        foreach (self::PAIRS as [$name, $weight]) {
            $total@weight@ = $weight;
        }
    }
}
"#;

#[test]
fn a_row_of_a_table_says_what_it_holds() {
    check(
        FIXTURE,
        &[
            Query::hover("a field of a row", "label"),
            Query::hover("a destructured row", "weight"),
        ],
        expect![[r#"
            a field of a row
            - code: non-falsy-string $label
            - note: assigned
            a destructured row
            - code: int $total
            - note: assigned
        "#]],
    );
}
