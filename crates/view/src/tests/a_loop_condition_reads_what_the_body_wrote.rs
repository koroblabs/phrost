//! A loop's condition runs again before every pass, so it reads what the body wrote on the pass
//! before -- the direction a position walk cannot see, already taken for a read in the body below
//! the write. Without it `$h = NULL; while ($h === NULL) { $h = next(); }` read `$h` in the
//! condition as certainly null, and Symfony's `ErrorHandler` loop guard as always false. A
//! `foreach` subject is the control: it is read once, before any pass.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_while_and_a_for_condition_read_the_body_and_a_foreach_subject_does_not() {
    check_view(
        r#"
//- /src/a.php
<?php
function next_value(): ?array { return null; }

function in_while(): void
{
    $h = null;
    while ($@while@h === null) {
        $h = next_value();
    }
}

function in_for(): void
{
    $h = null;
    for ($i = 0; $@for@h === null; $i++) {
        $h = next_value();
    }
}

function subject(): void
{
    $rows = null;
    foreach ($ro@foreach@ws ?? [] as $row) {
        $rows = [1];
    }
}
"#,
        &[
            Query::variable_type("a while condition", "while"),
            Query::variable_type("a for condition", "for"),
            Query::variable_type("a foreach subject", "foreach"),
        ],
        expect![[r#"
            a while condition
            - ?array
            a for condition
            - ?array
            a foreach subject
            - null
        "#]],
    );
}
