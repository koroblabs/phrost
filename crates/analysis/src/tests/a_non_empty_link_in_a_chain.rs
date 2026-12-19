//! A conditional return whose second link asks whether the value holds anything.
//!
//! `($items is object ? mixed : ($items is non-empty-array ? V : V|false))` is how a function that
//! takes a container or an object writes "the first element, or false for an empty one". The
//! non-empty test answers only yes -- nothing proving the value filled is not evidence that it is
//! empty -- and a chain refused it, so a call behind `if ($items)` read the declared union of every
//! branch. Unproven, the link is either branch: its own or what the rest of the chain settles.

use expect_test::expect;

use crate::tests::{Query, check};

const FIXTURE: &str = r#"
//- /src/Picks.php
<?php
namespace App;

/**
 * @template K of array-key
 * @template V
 * @param object|array<K, V> $items
 * @return ($items is object ? mixed : ($items is non-empty-array ? V : V|false))
 */
function first_pick(object|array $items): mixed { return false; }

final class Picks
{
    /**
     * @param array<string, int> $scores
     */
    public function top(array $scores): void
    {
        if ($scores) {
            $best@guarded@ = first_pick($scores);
        }
        $maybe@unguarded@ = first_pick($scores);
    }
}
"#;

#[test]
fn a_non_empty_link_settles_what_a_guard_proves() {
    check(
        FIXTURE,
        &[
            Query::hover("behind a guard the element", "guarded"),
            Query::hover("without one the element or false", "unguarded"),
        ],
        expect![[r#"
            behind a guard the element
            - code: int $best
            - note: assigned
            without one the element or false
            - code: int|false $maybe
            - note: assigned
        "#]],
    );
}
