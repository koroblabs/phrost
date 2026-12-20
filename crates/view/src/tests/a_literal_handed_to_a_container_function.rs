//! An array literal handed to a function that takes a container says what it holds.
//!
//! A literal resolves as a shape, which has values rather than an element, so the readers asking
//! for an element found none: `array_map(fn ($s) => $s->weight(), [$one, $two])` typed nothing
//! for `$s`, and a function returning its `array<K, V>` argument handed back a bare `array`
//! because a record does not survive a call. It does survive as what it says about every slot at
//! once -- unless the call combines it with another argument (`array_merge`), or the parameter is a
//! template something else binds as well (`array_reduce`'s accumulator).

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_literal_handed_to_a_container_function_says_what_it_holds() {
    check_view(
        r#"
//- /src/Slot.php
<?php
namespace Yard;

final class Slot
{
    public function weight(): int { return 1; }
}

//- /stubs/array.php
<?php
/**
 * @template K of array-key
 * @template V
 * @template S
 * @template U
 *
 * @param (callable(V): U)|(callable(V, S): U)|null $callback
 * @param array<K, V> $array
 * @param array<S> ...$arrays
 *
 * @return ($array is list<V>
 *     ? ($array is non-empty-list<V> ? non-empty-list<U> : list<U>)
 *     : ($array is non-empty-array<K, V> ? non-empty-array<K, U> : array<K, U>))
 */
function array_map(?callable $callback, array $array, array ...$arrays): array {}

/**
 * @template K of array-key
 * @template V
 *
 * @param array<K, V> $array
 * @param null|(callable(V, K): mixed)|(callable(V): mixed)|(callable(K): mixed) $callback
 *
 * @return array<K, V>
 */
function array_filter(array $array, ?callable $callback = null, int $mode = 0): array {}

//- /stubs/more.php
<?php
/**
 * @param array ...$arrays
 * @return array
 */
function array_merge(array ...$arrays): array {}

/**
 * @template V
 * @template R
 * @param array<V> $array
 * @param callable(R, V): R $callback
 * @param R $initial
 * @return R
 */
function array_reduce(array $array, callable $callback, mixed $initial = null): mixed {}

//- /src/weigh.php
<?php
namespace Yard;

/**
 * @template K of array-key
 * @template V
 * @param array<K, V> $all
 * @return array<K, V>
 */
function kept(array $all): array { return $all; }

function weigh(Slot $one, Slot $two, ?string $tag, array $more): void
{
    $w@weights@eights = array_map(fn ($slot) => $slot->weight(), [$one, $two]);
    $h@heavy@eavy = array_filter([$one, $two], fn ($slot) => $slot->weight() > 1);
    $k@kept@ept = kept([$one, $two]);
    $n@named@amed = kept(['first' => $one, 'second' => $two]);
    $t@tags@ags = array_filter(['main' => 'x', 'side' => $tag]);
    $m@merged@erged = array_merge(['first' => $one], $more);
    $r@reduced@educed = array_reduce($more, fn ($all, $row) => [...$all, $row], []);
}
"#,
        &[
            Query::variable_type("mapped over a literal", "weights"),
            Query::variable_type("filtered from a literal", "heavy"),
            Query::variable_type("an array<K, V> handed back", "kept"),
            Query::variable_type("keyed by strings", "named"),
            Query::variable_type("a table filtered of its null", "tags"),
            Query::variable_type("combined with another argument", "merged"),
            Query::variable_type("an accumulator started empty", "reduced"),
        ],
        expect![[r#"
            mapped over a literal
            - int[]
            filtered from a literal
            - Slot[]
            an array<K, V> handed back
            - Slot[]
            keyed by strings
            - array<non-falsy-string, Slot>
            a table filtered of its null
            - array<non-falsy-string, non-falsy-string>
            combined with another argument
            - array
            an accumulator started empty
            - array
        "#]],
    );
}
