//! A list each of whose elements is read off an argument: `array_chunk()`'s `list<list<V>>`.
//!
//! The branch kinds that read an argument say what one value is, or one container of it, and
//! the call nearly everyone writes -- without `$preserve_keys` -- is a container of those. It
//! erased to a bare `array`, so a chunk's elements were nothing. The preserving branch beside it,
//! `list<array<K, V>>`, is the argument's own spelling and was read all along.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_list_of_lists_holds_what_the_argument_held() {
    check_view(
        r#"
//- /src/chunk.php
<?php
/**
 * @template K as array-key
 * @template V
 * @param array<K, V> $array
 * @return ($preserve_keys is true ? list<array<K, V>> : list<list<V>>)
 */
function chunk(array $array, int $length, bool $preserve_keys = false): array {}

//- /src/Runner.php
<?php
namespace App;

class Promise {}

class Runner
{
    /**
     * @param Promise[] $promises
     * @param array<string, int> $byName
     */
    public function go(array $promises, array $byName): void
    {
        $l@lists@ists = chunk($promises, 10);
        $k@kept@ept = chunk($byName, 2, true);
        foreach (chunk($byName, 5) as $chunk) {
            $o@one@ne = $chunk;
        }
    }
}
"#,
        &[
            Query::variable_type("chunks of the argument's elements", "lists"),
            Query::variable_type("chunks that keep the keys", "kept"),
            Query::variable_type("one chunk", "one"),
        ],
        expect![[r#"
            chunks of the argument's elements
            - Promise[][]
            chunks that keep the keys
            - array<string, int>[]
            one chunk
            - int[]
        "#]],
    );
}
