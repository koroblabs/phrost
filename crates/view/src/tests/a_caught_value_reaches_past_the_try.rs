//! A `catch` that binds a name and falls through is a write the code after its `try` may have come
//! by, and joins with what the name held on the path that threw nothing.
//!
//! What a clause hands on is what the name holds at its end, so a guard inside it counts; a clause
//! that leaves -- rethrows, returns -- hands nothing on, and a `try` body that leaves hands nothing
//! on either. The other arm of an `if` never ran the `try` at all, and a write after the `try`
//! replaces the join, as any write does.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_caught_value_joins_with_the_value_before_the_try() {
    check_view(
        r#"
//- /src/a.php
<?php
final class Missing extends \Exception {}
final class Broken extends \Exception {}
function risky(): bool { return true; }
function example(bool $flag): void {
    $e = null;
    try { risky(); } catch (Missing $e) {} catch (Broken $e) {}
    $a@joined@ = $e;

    $k = null;
    try { risky(); } catch (Missing $k) { $g@inside@ = $k; }

    $f = null;
    try { risky(); } catch (Missing $f) { throw $f; }
    $b@rethrown@ = $f;

    $g = null;
    if ($flag) {
        try { risky(); } catch (Missing $g) {}
    } else {
        $c@otherarm@ = $g;
    }

    $h = null;
    try { risky(); } catch (Missing $h) {}
    $h = 5;
    $d@rewritten@ = $h;

    try { risky(); } catch (Missing $i) {}
    $e@unset@ = $i;

    $j = null;
    try {
        risky();
        return;
    } catch (\Exception $j) {
        if (!$j instanceof Broken) {
            throw $j;
        }
    }
    $f@narrowedinside@ = $j;
}
"#,
        &[
            Query::variable_type("both clauses and the null", "joined"),
            Query::variable_type("inside the clause, past a null above the try", "inside"),
            Query::variable_type("a clause that rethrows", "rethrown"),
            Query::variable_type("the other arm", "otherarm"),
            Query::variable_type("written after", "rewritten"),
            Query::variable_type("nothing before the try", "unset"),
            Query::variable_type("narrowed inside, the try leaves", "narrowedinside"),
        ],
        expect![[r#"
            both clauses and the null
            - Missing|Broken|null
            inside the clause, past a null above the try
            - Missing
            a clause that rethrows
            - null
            the other arm
            - null
            written after
            - int
            nothing before the try
            - Missing
            narrowed inside, the try leaves
            - Broken
        "#]],
    );
}
