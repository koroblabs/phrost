//! A name bound to a value no path can describe -- `$repo->{$method}()` -- is bound, to something
//! unknown, and the path that skipped a branch's write still holds it. Read as unbound, Symfony's
//! `UniqueEntityValidator` made `$result` only ever the `Traversable` its `IteratorAggregate`
//! branch wrote, and `is_array($result)` below as always false. A name nothing bound before the
//! branch is the control: there the write is the whole answer.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn an_undescribed_value_stays_among_the_operands_and_an_unbound_name_does_not() {
    check_view(
        r#"
//- /src/a.php
<?php
class Pen {}

function dynamic(object $repo, string $method): void
{
    $result = $repo->{$method}();
    if ($result instanceof \IteratorAggregate) {
        $result = $result->getIterator();
    }
    $res@dynamic@ult;
}

function unbound(bool $c): void
{
    if ($c) {
        $pen = new Pen();
    }
    $pe@unbound@n;
}
"#,
        &[
            Query::variable_type("bound to an undescribed value", "dynamic"),
            Query::variable_type("bound by the branch alone", "unbound"),
        ],
        expect![[r#"
            bound to an undescribed value
            - (no type)
            bound by the branch alone
            - Pen
        "#]],
    );
}
