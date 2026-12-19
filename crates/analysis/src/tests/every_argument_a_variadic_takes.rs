//! A variadic parameter takes every argument from its position on, and each is checked.
//!
//! The pairing gave the variadic the first argument written there and nothing after it, so
//! `merge([], $parts)` checked the `[]` and never looked at `$parts`; and the sentinel check stopped
//! at a variadic altogether. And what a templated function hands back is the argument *as the
//! parameter took it*: `array ...$arrays` throws on a `false`, so the `false` is not part of the
//! result -- it is reported once, at the argument, and not again as something the result may be.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn every_argument_past_the_first_is_checked_and_the_result_is_what_the_parameter_took() {
    check(
        r#"
//- /src/Merge.php
<?php
/**
 * @template K of array-key
 * @template V
 * @param array<K, V> ...$arrays
 * @return array<K, V>
 */
function merge_all(array ...$arrays): array {}

function count_all(int ...$counts): int {}

/** @return list<string> */
function names(): array {}

/** @param list<string>|false $parts */
function gather($parts, ?array $extra): array
{
    count_all(1, 'two');
    merge_all([], $parts);
    merge_all([], [], $extra);
    $merged = merge_all(names(), $parts);
    return $merged;
}
"#,
        expect![[r#"
            18:18-18:23 error [incompatible-argument] $counts takes int, and this is non-falsy-string
            19:19-19:25 warning [possibly-false-argument] $arrays takes array, and this may be false
            20:23-20:29 warning [possibly-null-argument] $arrays takes array, and this may be null
            21:34-21:40 warning [possibly-false-argument] $arrays takes array, and this may be false
        "#]],
    );
}
