//! A filter keeps what its callback says yes to, and the callback says yes where its condition
//! holds.
//!
//! `array_filter($rows, fn ($row) => $row !== null)` is how PHP spells "drop the misses", and the
//! declaration can only say `array<K, V>` -- so every `foreach` over the result read the null the
//! callback had just taken out. The condition is read by the reader `if (...)` uses, and a type
//! predicate named rather than called (`is_int(...)`, `'is_string'`) by the table `if (is_int($x))`
//! reads. A condition that proves nothing, and a third argument handing the callback the key,
//! leave the declaration standing.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_filter_keeps_what_its_callback_proves() {
    check_view(
        r#"
//- /stubs/array.php
<?php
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

//- /src/Crate.php
<?php
namespace Yard;

final class Crate
{
    public function sealed(): bool { return true; }
}

//- /src/sort.php
<?php
namespace Yard;

/**
 * @param list<Crate|null> $crates
 * @param list<int|false> $offsets
 * @param list<string|int> $labels
 * @param array<string, ?Crate> $byName
 */
function sort_out(array $crates, array $offsets, array $labels, array $byName): void
{
    $n@named@amed = array_filter($byName, fn ($crate) => $crate !== null);
    $p@present@resent = array_filter($crates, fn ($crate) => $crate !== null);
    $k@kinds@inds = array_filter($crates, static function ($crate) {
        return $crate instanceof Crate;
    });
    $o@offsets@ffsets = array_filter($offsets, is_int(...));
    $l@labels@abels = array_filter($labels, 'is_string');
    $s@sealed@ealed = array_filter($crates, fn ($crate) => $crate?->sealed());
    $a@any@ny = array_filter($crates, fn ($crate) => $offsets !== []);
    $b@by_key@y_key = array_filter($crates, fn ($index) => $index !== null, 2);
}
"#,
        &[
            Query::variable_type("a closure ruling null out", "present"),
            Query::variable_type("keyed by strings, which it keeps", "named"),
            Query::variable_type("a long-hand closure testing the class", "kinds"),
            Query::variable_type("a first-class type predicate", "offsets"),
            Query::variable_type("a type predicate named by a string", "labels"),
            Query::variable_type("a nullsafe call that held proves its receiver", "sealed"),
            Query::variable_type("a condition about something else", "any"),
            Query::variable_type("a mode handing the callback something else", "by_key"),
        ],
        expect![[r#"
            a closure ruling null out
            - Crate[]
            keyed by strings, which it keeps
            - array<string, Crate>
            a long-hand closure testing the class
            - Crate[]
            a first-class type predicate
            - int[]
            a type predicate named by a string
            - string[]
            a nullsafe call that held proves its receiver
            - Crate[]
            a condition about something else
            - array<int, ?Crate>
            a mode handing the callback something else
            - array<int, ?Crate>
        "#]],
    );
}
