//! Control leaves a loop nothing breaks out of only when its condition failed, so past it the
//! value is what that failure proves -- read where the condition is, which is the value on the way
//! in joined with what the body wrote. A `break` anywhere in the body proves nothing; a
//! `do ... while` and a `for`'s last condition prove the same as a `while`. Nothing is proved about
//! what a call answered, since the loop stopped because that changed: the `do ... while` after
//! `while ($row = next())` is fed by a fresh call. And a loop in a `switch` arm that returns says
//! nothing in the arm after it.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn past_the_loop_its_condition_failed() {
    check_view(
        r#"
//- /src/a.php
<?php
class Node {}
function find(): ?Node { return null; }

function from_null(): void
{
    $h = null;
    while ($h === null) {
        $h = find();
    }
    $h@from_null@;
}

function broken(): void
{
    $h = find();
    while ($h === null) {
        if (rand()) {
            break;
        }
        $h = find();
    }
    $h@broken@;
}

function tested_last(): void
{
    do {
        $h = find();
    } while (!$h);
    $h@tested_last@;
}

function counted(): void
{
    for ($h = find(); $h === null; $h = find()) {
    }
    $h@counted@;
}

function called_again(): void
{
    while ($row = find()) {
    }
    do {
        $a = $row;
        $a@called_again@;
    } while ($row = find());
}

function another_arm(string $kind): void
{
    $h = find();
    switch ($kind) {
        case 'a':
            while ($h === null) {
                $h = find();
            }
            return;
        case 'b':
            $h@another_arm@;
    }
}
"#,
        &[
            Query::variable_type("from null, written in the body", "from_null"),
            Query::variable_type("a break in the body", "broken"),
            Query::variable_type("a do-while", "tested_last"),
            Query::variable_type("a for", "counted"),
            Query::variable_type("a fresh call after the loop", "called_again"),
            Query::variable_type("a loop in an arm that returned", "another_arm"),
        ],
        expect![[r#"
            from null, written in the body
            - Node
            a break in the body
            - ?Node
            a do-while
            - Node
            a for
            - Node
            a fresh call after the loop
            - ?Node
            a loop in an arm that returned
            - ?Node
        "#]],
    );
}
