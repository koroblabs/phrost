//! A parameter's docblock saying what a nullable array holds and leaving the null out.
//!
//! Lowering puts the null back, since a value of the parameter may be one whatever the comment
//! claims -- so the omission is not in the type any more, and the check reads it off what lowering
//! kept.

use expect_test::expect;

use super::diagnostics::check_asked_for;

#[test]
fn an_array_docblock_leaving_out_the_null_is_reported_and_one_keeping_it_is_not() {
    check_asked_for(
        r#"
//- /src/app.php
<?php
final class Row {}

/**
 * @param list<int> $ids
 * @param Row[] $rows
 * @param array<string, Row>|null $byName
 * @param list<int> $required
 */
function load(?array $ids, ?array $rows, ?array $byName, array $required): void {}
"#,
        &["doc-param-omits-null"],
        expect![[r#"
            10:22-10:26 warning [doc-param-omits-null] @param array<int, int> $ids leaves out the null the native ?array takes
            10:35-10:40 warning [doc-param-omits-null] @param Row[] $rows leaves out the null the native ?array takes
        "#]],
    );
}
