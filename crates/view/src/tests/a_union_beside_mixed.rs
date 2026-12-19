//! A union with `mixed` in it is `mixed`, whichever spelling the `mixed` arrived in. A built one
//! always folded; a written one -- a `mixed $payload` parameter -- did not, because the union
//! constructor has no file to read, and a queue built from it rendered `array{0: mixed}|mixed`
//! where nothing was known.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn mixed_swallows_what_stands_beside_it() {
    check_view(
        r#"
//- /src/a.php
<?php
function drain(mixed $payload): void
{
    $pending = [[$payload]];
    for ($n = 0; $n < 3; ++$n) {
        $batch = $pending[$n];
        foreach ($batch as $item) {
            $pending[] = $item;
        }
        $batch@queued@;
    }
}

/** @param array{id: int, extra: mixed} $row */
function pick(array $row, string $key): void
{
    $value = $row[$key];
    $value@keyed@;
}
"#,
        &[
            Query::variable_type("an element appended from a mixed", "queued"),
            Query::variable_type("a key nothing names on a shape with a mixed field", "keyed"),
        ],
        expect![[r#"
            an element appended from a mixed
            - mixed
            a key nothing names on a shape with a mixed field
            - mixed
        "#]],
    );
}
