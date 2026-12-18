//! `($flags is int-mask<A, B> ? ... : ...)` -- a test of which bits a call set, stored whole.
//!
//! The operands are kept as written, because a constant's value is in the file that declares it.
//! Held here as well as at the view, for the reason `receiver_out` gives.

use expect_test::expect;

use super::check_index;

const ENCODE: &str = r#"
//- /src/encode.php
<?php
const JSON_PRETTY_PRINT = 128;
/**
 * @return ($flags is int-mask<JSON_PRETTY_PRINT, 64> ? string|false : string)
 */
function encode(mixed $value, int $flags = 0): string|false {}
"#;

#[test]
fn a_mask_test_is_in_the_dump_and_survives_the_cache() {
    check_index(
        ENCODE,
        expect![[r#"
        state ready
        file src/encode.php [User]
          function encode @ 6:10-6:16
          constant JSON_PRETTY_PRINT @ 2:7-2:24
          function encode(mixed $value, int $flags = 0): string|false  returns, if argument 1 is int-mask<JSON_PRETTY_PRINT|64>, string|false and otherwise string by default true
          constant JSON_PRETTY_PRINT: int
        catalog
          [const] JSON_PRETTY_PRINT -> src/encode.php (JSON_PRETTY_PRINT)
          [function] encode -> src/encode.php (encode)
        namespaces
        declared keys
        dispatched keys
    "#]],
    );
    super::cache::check_round_trip(ENCODE);
}
