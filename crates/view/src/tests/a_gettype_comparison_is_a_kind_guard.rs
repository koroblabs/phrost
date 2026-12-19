//! `gettype($x) === 'integer'` is `is_int($x)`, spelled with the name `gettype()` answers.
//!
//! A body holds no literal's text, so the guard carries the literal and the view reads which of the
//! nine names it is. A `switch (gettype($x))` reaches it through the comparison every `case` is.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_type_name_compared_with_gettype_narrows_like_the_predicate() {
    check_view(
        r#"
//- /src/a.php
<?php
function run(int|string|null $v): void
{
    if (gettype($v) === 'integer') {
        $v@holds@;
    } else {
        $v@fails@;
    }
    if ('string' != \gettype($v)) {
        $v@loose@;
    }
    switch (gettype($v)) {
        case 'NULL':
            $v@null@;
            break;
        case 'string':
            $v@arm@;
            break;
    }
    if (gettype($v) === 'Integer') {
        $v@unknown@;
    }
}
"#,
        &[
            Query::variable_type("the name held", "holds"),
            Query::variable_type("the name failed", "fails"),
            Query::variable_type("loosely, mirrored", "loose"),
            Query::variable_type("a case naming null", "null"),
            Query::variable_type("a case below it", "arm"),
            Query::variable_type("a name gettype never answers", "unknown"),
        ],
        expect![[r#"
            the name held
            - int
            the name failed
            - string|null
            loosely, mirrored
            - int|null
            a case naming null
            - null
            a case below it
            - string
            a name gettype never answers
            - int|string|null
        "#]],
    );
}
