//! A returned class whose slot is a union of what the receiver held and what the call was handed.
//!
//! `merge()` and `concat()` on every collection are `@return static<TKey, TValue|TMergeValue>`: the
//! elements of the result are the receiver's and the argument's. Read as one written type, the
//! method's own template in the union named nothing and fell out, so merging chapters into pages
//! held only pages -- a type narrower than the truth, which reports correct code.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_merged_collection_holds_both_kinds_of_element() {
    check_view(
        r#"
//- /src/Shelf.php
<?php
namespace App;

final class Leaf { public function slug(): string { return ''; } }
final class Section { public function depth(): int { return 0; } }

/**
 * @template TKey of array-key
 * @template TValue
 * @implements \IteratorAggregate<TKey, TValue>
 */
final class Shelf implements \IteratorAggregate
{
    /**
     * @template TMergeValue
     * @param iterable<TKey, TMergeValue> $items
     * @return static<TKey, TValue|TMergeValue>
     */
    public function merge(iterable $items): static { return $this; }

    /**
     * @template TPad
     * @param TPad $value
     * @return static<int, TValue|TPad>
     */
    public function pad(int $size, mixed $value): static { return $this; }

    /** @return TValue|null */
    public function first(): mixed { return null; }

    public function getIterator(): \Iterator { return new \ArrayIterator([]); }
}

final class Library
{
    /**
     * @param Shelf<int, Leaf> $leaves
     * @param Shelf<int, Section> $sections
     */
    public function run(Shelf $leaves, Shelf $sections): void
    {
        $all = $leaves->merge($sections);
        $padded = $leaves->pad(3, new Section());
        $a@all@ll;
        $p@padded@added;
    }
}
"#,
        &[
            Query::variable_type("merged", "all"),
            Query::variable_type("padded", "padded"),
        ],
        expect![[r#"
            merged
            - Shelf<int, Leaf|Section>
            padded
            - Shelf<int, Leaf|Section>
        "#]],
    );
}
