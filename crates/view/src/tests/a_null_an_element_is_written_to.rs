//! `$out = null;` and then `$out[] = ...`: PHP makes an array of the null, so the name is an array
//! past the write, and an array or the null where the write may not have run.
//!
//! Read as the null alone, `is_array($out)` below such a loop was always false and every `$out`
//! handed on was null -- WordPress's FTP client and SimplePie both write it, found by
//! `impossible-type-check`.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn an_element_written_to_a_null_makes_it_an_array_where_the_write_ran() {
    check_view(
        r#"
//- /src/a.php
<?php
function run(array $rows, bool $b): void
{
    $branch = null;
    if ($b) {
        $branch[] = 1;
    }
    $bran@branch@ch;

    $loop = null;
    foreach ($rows as $row) {
        $loop[] = $row;
    }
    $lo@loop@op;

    $always = null;
    $always['k'] = 1;
    $alw@always@ays;

    $untouched = null;
    $untou@untouched@ched;
}
"#,
        &[
            Query::variable_type("written in a branch", "branch"),
            Query::variable_type("written in a loop", "loop"),
            Query::variable_type("written on every path", "always"),
            Query::variable_type("never written", "untouched"),
        ],
        expect![[r#"
            written in a branch
            - ?array
            written in a loop
            - ?array
            written on every path
            - array
            never written
            - null
        "#]],
    );
}
