//! A guard written over `$payload['k'] ?? NULL` narrows `$payload['k']` itself.
//!
//! The coalesce is the left operand wherever that is set and not null, and the right operand is the
//! null -- so whatever a guard proves of the result, it proves of the element: `is_array(...)` holding
//! means the element is an array, and failing means it is not (or is absent, which a read answers
//! with the same null). The idiom is how application code reads a decoded payload, and reading only
//! the container left every then-branch's element as whatever the payload declared.
//!
//! Only over the null literal: `?? ''` may be the default, and a claim about the result then says
//! nothing about the element.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_guard_over_a_null_default_narrows_the_element_on_both_sides() {
    check_view(
        r#"
//- /src/Intake.php
<?php
namespace App;

final class Intake
{
    /** @param array<string, list<int>|string> $payload */
    public function read(array $payload): void
    {
        $rows = is_array($payload['rows'] ?? NULL) ? $payload['rows'] : [];
        if (!is_array($payload['label'] ?? NULL)) {
            $label = $payload['label'];
        }
        $loose = is_string($payload['note'] ?? '') ? $payload['note'] : '';
        $r@rows@ows;
        $l@label@abel;
        $l@loose@oose;
    }
}
"#,
        &[
            Query::variable_type("then-branch over a null default", "rows"),
            Query::variable_type("failing side", "label"),
            Query::variable_type("a default that is not null", "loose"),
        ],
        expect![[r#"
            then-branch over a null default
            - array<int, int>
            failing side
            - string
            a default that is not null
            - array<int, int>|string|string
        "#]],
    );
}
