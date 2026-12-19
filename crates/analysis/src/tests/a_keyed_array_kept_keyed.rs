//! An array handed back keyed the way it came in.
//!
//! `array_reverse`, `array_slice`, `array_unique` and `array_map` over a single array keep the keys
//! of an `array<string, V>`, and their declarations say so with an `array<K, V>` branch beside the
//! `list<V>` a list argument picks. Both read as one container of the elements -- a list -- so
//! every key over the result was an `int`, and a string parameter fed from it was reported for an
//! integer it is never handed. `array_map` over two arrays renumbers, which its declaration does
//! not say, and stays a list; `array_values` renumbers by its declaration and does too.

use expect_test::expect;

use super::diagnostics::check;

const FIXTURE: &str = r#"
//- /stubs/standard.php  stub
<?php
/**
 * @template K of array-key
 * @template V
 * @param array<K, V> $array
 * @return ($array is list<V> ? list<V> : array<K, V>)
 */
function array_reverse(array $array, bool $preserve_keys = false): array {}

/**
 * @template K as array-key
 * @template V
 * @template S
 * @template U
 * @param (callable(V): U)|(callable(V, S): U)|null $callback
 * @param array<K, V> $array
 * @param array<S> ...$arrays
 * @return ($array is list<V> ? list<U> : array<K, U>)
 */
function array_map(?callable $callback, array $array, array ...$arrays): array {}

/**
 * @template K of array-key
 * @template V
 * @param array<K, V> $array
 * @return list<V>
 */
function array_values(array $array): array {}

//- /src/Board.php
<?php
declare(strict_types=1);

namespace App;

final class Board
{
    /**
     * @param array<string, int> $points
     */
    public function render(array $points): void
    {
        foreach (array_reverse($points) as $player => $score) {
            $this->line($player, $score);
        }
        foreach (array_map(fn (int $p): int => $p * 10, $points) as $player => $score) {
            $this->line($player, $score);
        }
        foreach (array_map(fn (int $a, int $b): int => $a + $b, $points, $points) as $slot => $sum) {
            $this->line($slot, $sum);
        }
        foreach (array_values($points) as $slot => $score) {
            $this->line($slot, $score);
        }
    }

    private function line(string $player, int $score): void {}
}
"#;

#[test]
fn a_string_keyed_array_comes_back_keyed_by_strings() {
    check(
        FIXTURE,
        expect![[r#"
        20:25-20:30 error [incompatible-argument] $player takes string, and this is int
        23:25-23:30 error [incompatible-argument] $player takes string, and this is int
    "#]],
    );
}
