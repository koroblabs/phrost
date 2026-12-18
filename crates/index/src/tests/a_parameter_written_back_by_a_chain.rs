//! A conditional `@param-out` -- what a by-reference parameter holds once the call returns, picked
//! by the arguments -- stored whole.
//!
//! Held here as well as at the view, for the reason `receiver_out` gives: each link is a test and a
//! branch, and a codec or renderer dropping either is invisible to a feature test on a freshly
//! built index.

use expect_test::expect;

use super::check_index;

const MATCHER: &str = r#"
//- /src/match.php
<?php
/**
 * @param-out (
 *     $flags is 256|257 ? array<array{string, int}> : (
 *     $flags is -1 ? null :
 *     array<string>
 * )) $matches
 *
 * @return 0|1|false
 */
function matches(string $pattern, &$matches = [], int $flags = 0): int|false {}
"#;

#[test]
fn a_conditional_param_out_is_in_the_dump_and_survives_the_cache() {
    check_index(
        MATCHER,
        expect![[r#"
            state ready
            file src/match.php [User]
              function matches @ 11:10-11:17
              function matches(string $pattern, &$matches = [], int $flags = 0): int|false  $matches -> array<array{0: string, 1: int}>|string[]|null leaves in argument 1, if argument 2 is 256, array<array{0: string, 1: int}> (by default false); if argument 2 is 257, array<array{0: string, 1: int}> (by default false); if argument 2 is -1, null (by default false), and otherwise string[]
            catalog
              [function] matches -> src/match.php (matches)
            namespaces
            declared keys
            dispatched keys
        "#]],
    );
    super::cache::check_round_trip(MATCHER);
}
