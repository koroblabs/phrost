//! A key nothing here can name, read from one of several shapes, is what any of them holds there --
//! in each of a union's spellings, a docblock's written one included -- and a `false` or null
//! beside them is a null in the slot, since PHP reads either by any key as null. An `isset` of the
//! slot then takes that null off. Symfony's `HttpClientTrait::parseUrl` reads `$parts[$part]`
//! below `isset($parts[$part])`, where `$parts` is `parse_url()`'s shapes and, on one path, the
//! `false` nobody checked.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn every_shape_answers_and_a_sentinel_is_a_null() {
    check_view(
        r#"
//- /src/a.php
<?php
/**
 * @param array{a: ?string}|array{b: int} $p
 * @param array{a: string}|false $q
 */
function read(array $p, array|false $q, string $k): void
{
    $a = $p[$k];
    $b = $q[$k];
    if (isset($p[$k])) {
        $c = $p[$k];
        $c@guarded@;
    }
    $a@shapes@;
    $b@sentinel@;
}
"#,
        &[
            Query::variable_type("one of several shapes", "shapes"),
            Query::variable_type("a shape or false", "sentinel"),
            Query::variable_type("under an isset of the slot", "guarded"),
        ],
        expect![[r#"
            one of several shapes
            - string|int|null
            a shape or false
            - ?string
            under an isset of the slot
            - string|int
        "#]],
    );
}
