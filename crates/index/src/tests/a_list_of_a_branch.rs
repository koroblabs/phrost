//! `list<list<V>>` stored as a list of what the inner branch reads, beside the argument's own
//! spelling `list<array<K, V>>`, which is a container of whatever the argument is.

use expect_test::expect;

use super::check_index;

#[test]
fn a_list_of_an_argument_branch_is_stored_as_one() {
    check_index(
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
"#,
        expect![[r#"
            state ready
            file src/chunk.php [User]
              function chunk @ 8:10-8:15
              function chunk(array $array, int $length, bool $preserve_keys = false): array  returns, if argument 2 is true, a container of whatever argument 0 is and otherwise a list of a container of what argument 0 holds by default false
            catalog
              [function] chunk -> src/chunk.php (chunk)
            namespaces
            declared keys
            dispatched keys
        "#]],
    );
}
