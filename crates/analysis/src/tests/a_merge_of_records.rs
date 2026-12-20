//! `array_merge` of arrays whose every key is written out is known key by key.
//!
//! A later string key overwrites an earlier one, and integer keys are renumbered from zero -- PHP's
//! rule, which a docblock cannot state, so the declaration's `array<K, V>` read as a bare `array`.
//! A union of rows naming the same keys merges as one row; anything else keeps the declaration.

use expect_test::expect;

use crate::tests::{Query, check};

const FIXTURE: &str = r#"
//- /stubs/standard.php  stub
<?php
/**
 * @template K of array-key
 * @template V
 * @param array<K, V> ...$arrays
 * @return array<K, V>
 */
function array_merge(array ...$arrays): array {}

//- /src/Rows.php
<?php
namespace App;

function rows(array $extra, bool $long): void
{
    $base = ['kind' => 'daily', 'size' => 3];
    $tune = ['size' => 'large', 'shown' => true];
    $a@overwritten@ = array_merge($base, $tune);

    $b@renumbered@ = array_merge([7, 8], ['x' => 1], [9]);

    $kinds = [['name' => 'hour', 'unit' => 'h'], ['name' => 'day', 'unit' => 'd']];
    foreach ($kinds as $kind) {
        $c@from_a_union@ = array_merge($kind, ['long' => $long]);
    }

    $d@with_a_map@ = array_merge($base, $extra);
}
"#;

#[test]
fn a_merge_of_records_is_a_record() {
    check(
        FIXTURE,
        &[
            Query::hover(
                "a later string key overwrites an earlier one",
                "overwritten",
            ),
            Query::hover("integer keys are renumbered in order", "renumbered"),
            Query::hover("rows naming the same keys merge as one", "from_a_union"),
            Query::hover(
                "one argument that is not a record keeps the declaration",
                "with_a_map",
            ),
        ],
        expect![[r#"
            a later string key overwrites an earlier one
            - code: array{kind: 'daily', size: 'large', shown: true} $a
            - note: assigned
            integer keys are renumbered in order
            - code: array{0: 7, 1: 8, x: 1, 2: 9} $b
            - note: assigned
            rows naming the same keys merge as one
            - code: array{name: 'hour'|'day', unit: 'h'|'d', long: bool} $c
            - note: assigned
            one argument that is not a record keeps the declaration
            - code: array $d
            - note: assigned
        "#]],
    );
}
