//! A table built from a list: keyed by what the list holds.
//!
//! `array_fill_keys($names, 0)` is keyed by the names and holds what the second argument was;
//! `array_flip($names)` is keyed by the names and holds where each one stood. Neither had a branch
//! of its own, so the first answered the bare `array` and the second a list of the positions --
//! `int` keys where every key is a name. And `array_combine` asked its keys argument for a uniform
//! element, which a literal list of names does not have, so `['tall', 'wide']` keyed it by any key.
//!
//! A key is the value as PHP stores it, which the first two do by way of a string -- a float is its
//! text, `null` the empty string -- and `array_flip` does by refusing anything but an integer or a
//! string. Every case here was run against PHP 8.6 first.

use expect_test::expect;

use crate::tests::{Query, check};

const FIXTURE: &str = r#"
//- /stubs/standard.php  stub
<?php
/**
 * @template K of array-key
 * @template V
 * @param array<K> $keys
 * @param V $value
 * @return ($keys is non-empty-array<K> ? non-empty-array<K, V> : array<K, V>)
 */
function array_fill_keys(array $keys, mixed $value): array {}

/**
 * @template K as array-key
 * @template V as array-key
 * @param array<K, V> $array
 * @return ($array is non-empty-array|non-empty-list ? non-empty-array<V, K> : array<V, K>)
 */
function array_flip(array $array): array {}

/**
 * @template K as array-key
 * @template V
 * @param array<K> $keys
 * @param array<V> $values
 * @return ($keys is non-empty-array|non-empty-list ? non-empty-array<K, V> : array<K, V>)
 */
function array_combine(array $keys, array $values): array {}

/**
 * @template K of array-key
 * @template V
 * @param array<K, V> $array
 * @return ($array is non-empty-array ? non-empty-list<K> : list<K>)
 */
function array_keys(array $array): array {}

//- /src/Shelf.php
<?php
namespace App;

final class Shelf
{
    /**
     * @param list<string> $labels
     * @param array<string, int> $weights
     * @param list<float> $ratios
     * @param list<?string> $tags
     */
    public function plan(array $labels, array $weights, array $ratios, array $tags): void
    {
        $seen@seen@ = array_fill_keys($labels, false);
        $order@order@ = array_flip($labels);
        $byWeight@by_weight@ = array_flip($weights);
        $sizes@sizes@ = array_combine(['tall', 'wide'], [2, 3]);
        $names@names@ = array_keys($weights);
        $byRatio@by_ratio@ = array_fill_keys($ratios, true);
        $byTag@by_tag@ = array_fill_keys($tags, 1);
        $flippedRatios@flipped_ratios@ = array_flip($ratios);
    }
}
"#;

#[test]
fn a_table_built_from_a_list_is_keyed_by_what_the_list_holds() {
    check(
        FIXTURE,
        &[
            Query::hover("keyed by the labels, holding the value passed", "seen"),
            Query::hover("keyed by the labels, holding their positions", "order"),
            Query::hover("a map flipped the other way round", "by_weight"),
            Query::hover("a literal list of names keys the result", "sizes"),
            Query::hover("the keys alone are still a list", "names"),
            Query::hover("a float key is its text, which may be a number", "by_ratio"),
            Query::hover("a null key is the empty string", "by_tag"),
            Query::hover(
                "array_flip stores no float, so nothing says what keys it",
                "flipped_ratios",
            ),
        ],
        expect![[r#"
            keyed by the labels, holding the value passed
            - code: array<string, false> $seen
            - note: assigned
            keyed by the labels, holding their positions
            - code: array<string, int> $order
            - note: assigned
            a map flipped the other way round
            - code: array<int, string> $byWeight
            - note: assigned
            a literal list of names keys the result
            - code: array<non-falsy-string, int> $sizes
            - note: assigned
            the keys alone are still a list
            - code: string[] $names
            - note: assigned
            a float key is its text, which may be a number
            - code: array<int|string, true> $byRatio
            - note: assigned
            a null key is the empty string
            - code: array<string, int> $byTag
            - note: assigned
            array_flip stores no float, so nothing says what keys it
            - code: array<int|string, int> $flippedRatios
            - note: assigned
        "#]],
    );
}
