//! PHP makes an array of a `null` or a `false` an element is written into, so a write under a test
//! that found the name empty leaves it an array on both paths: `if (!isset($x)) { $x[] = 1; }`
//! returns an array whichever way the `if` went. A write under a test of something else leaves the
//! path that skipped it holding the null it held, and that is still reported.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_write_under_a_test_of_the_name_takes_its_null_away() {
    check(
        r#"
//- /src/tags.php
<?php
function tags(?array $tags): array
{
    if (!isset($tags)) {
        $tags[] = 'none';
    }
    return $tags;
}

function labels(bool $fresh, ?array $cached): array
{
    $labels = $fresh ? null : $cached;
    if ($labels === null) {
        $labels['default'] = 'all';
    }
    return $labels;
}

function flags(false|array $flags): array
{
    if (!$flags) {
        $flags[] = 'off';
    }
    return $flags;
}

function notes(?array $notes, bool $more): array
{
    if ($more) {
        $notes[] = 'more';
    }
    return $notes;
}
"#,
        expect![[r#"
            32:12-32:18 warning [possibly-null-return] ?array returned where array is declared
        "#]],
    );
}
