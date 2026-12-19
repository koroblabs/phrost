//! A slot of a declared container written since the container was bound holds what was written
//! there, not what the declaration says every slot holds. `explode()` gives a `list<string>`, and
//! Symfony's Redis transport does `$now[1] += substr(...)` and then asks `is_float($now[1])`. A
//! write in a branch joins the declaration; a computed key since leaves it standing; a slot nobody
//! wrote is the declaration's.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn the_write_answers_for_its_own_slot_and_the_declaration_for_the_rest() {
    check_view(
        r#"
//- /src/a.php
<?php
/** @return list<string> */
function parts(): array { return []; }

function certain(): void
{
    $now = parts();
    $now[0] = 5;
    $now[1] += 3;
    $a = $now[0];
    $b = $now[1];
    $c = $now[2];
    $a@certain@;
    $b@compound@;
    $c@untouched@;
}

function branch(bool $flag): void
{
    $now = parts();
    if ($flag) {
        $now[0] = 5;
    }
    $a = $now[0];
    $a@branch@;
}

function computed(int $i): void
{
    $now = parts();
    $now[0] = 5;
    $now[$i] = 'x';
    $a = $now[0];
    $a@computed@;
}
"#,
        &[
            Query::variable_type("a certain write", "certain"),
            Query::variable_type("a compound write over a string", "compound"),
            Query::variable_type("a slot nobody wrote", "untouched"),
            Query::variable_type("a write in a branch", "branch"),
            Query::variable_type("a computed key since", "computed"),
        ],
        expect![[r#"
            a certain write
            - int
            a compound write over a string
            - int|float
            a slot nobody wrote
            - string
            a write in a branch
            - string|int
            a computed key since
            - int|non-falsy-string
        "#]],
    );
}
