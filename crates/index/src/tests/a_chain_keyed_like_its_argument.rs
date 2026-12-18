//! A chain of kind tests whose branches carry a key template only an argument's keys bind --
//! upstream's `str_replace()`. A branch that is the container alone is stored as keyed like the
//! argument; one that is a union with it, which says the call could be either, falls back to the
//! template's bound.

use expect_test::expect;

use super::check_index;

#[test]
fn a_key_template_in_a_chain_keys_the_container_like_its_argument() {
    check_index(
        r#"
//- /src/strrep.php
<?php
/**
 * @template K of array-key
 * @param string|array<K, scalar|Stringable|null> $subject
 * @return ($subject is string ? string : (
 *   $subject is array ? array<K, string> : string|array<K, string>
 * ))
 */
function strrep(array|string $subject): array|string {}
"#,
        expect![[r#"
            state ready
            file src/strrep.php [User]
              function strrep @ 9:10-9:16
              function strrep(array|string $subject): array|string  returns, if argument 0 is a string, string; if argument 0 is a array, a container keyed like argument 0, of string, and otherwise string|array<int|string, string>
            catalog
              [function] strrep -> src/strrep.php (strrep)
            namespaces
            declared keys
            dispatched keys
        "#]],
    );
}
