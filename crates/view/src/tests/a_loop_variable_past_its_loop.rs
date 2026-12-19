//! A loop's value variable past the loop: the loop may not have run, so it is the element or what
//! the name held before, and a loop in an arm that always leaves bound nothing at all. Laravel's
//! `withPivotValue($column, $value = null)` loops `foreach ($column as $name => $value)` inside an
//! `is_array` arm that returns, and the `@param mixed $value` below read as the loop's `string`.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn past_the_loop_the_element_joins_the_old_value_and_a_leaving_arm_binds_nothing() {
    check_view(
        r#"
//- /src/a.php
<?php
/**
 * @param array<string, string>|string $column
 * @param mixed $value
 */
function leaving($column, $value = null): void
{
    if (is_array($column)) {
        foreach ($column as $name => $value) {
            echo $name;
        }
        return;
    }
    $val@leaving@ue;
}

/** @param array<string, string> $column */
function skipped(array $column, int $value): void
{
    foreach ($column as $value) {
    }
    $val@skipped@ue;
}

/** @param array<string, string> $column */
function inside(array $column, int $value): void
{
    foreach ($column as $value) {
        $val@inside@ue;
    }
}
"#,
        &[
            Query::variable_type("a loop in an arm that returns", "leaving"),
            Query::variable_type("past a loop that may not have run", "skipped"),
            Query::variable_type("inside the loop", "inside"),
        ],
        expect![[r#"
            a loop in an arm that returns
            - mixed
            past a loop that may not have run
            - string|int
            inside the loop
            - string
        "#]],
    );
}
