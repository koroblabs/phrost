//! `@phpstan-assert-if-true WP_Error $thing` read on the branch where the call answered false.
//!
//! A call that would have answered true for a `WP_Error` answered false, so the value is not one --
//! the WordPress idiom `if (is_wp_error($r)) { return; }` and PHPStan's reading of it. Only for a
//! type whose negation is a type: a `non-empty-string` answered false says nothing this can hold.
//! And a null was never an instance of anything, so ruling a class out keeps it -- which a stored
//! `A|B|null`, carrying its null outside the union, used to lose.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn the_other_branch_of_an_assertion_proves_its_negation() {
    check_view(
        r#"
//- /src/a.php
<?php
class WP_Error {}
class Feed {}
/** @phpstan-assert-if-true WP_Error $thing */
function is_wp_error(mixed $thing): bool { return true; }
/** @phpstan-assert-if-true non-empty-string $s */
function is_filled(mixed $s): bool { return true; }
abstract class Shape {
    /** @phpstan-assert-if-true Circle $this */
    public function isRound(): bool { return true; }
}
class Circle extends Shape {}
class Square extends Shape {}
/** @return Feed|WP_Error */
function fetch() {}
/** @return Feed|WP_Error|null */
function maybe() {}
function example(string $s, Circle|Square $shape): void {
    $r = fetch();
    if (is_wp_error($r)) { return; }
    $a@left@ = $r;
    $q = maybe();
    if (is_wp_error($q)) { return; }
    $b@nullkept@ = $q;
    $n = maybe();
    if ($n instanceof WP_Error) { return; }
    $c@instanceof@ = $n;
    if (!is_filled($s)) {
        $d@kind@ = $s;
    }
    if ($shape->isRound()) { return; }
    $e@receiver@ = $shape;
}
"#,
        &[
            Query::variable_type("left the branch the tag names", "left"),
            Query::variable_type("a null is not an instance", "nullkept"),
            Query::variable_type("instanceof keeps the null too", "instanceof"),
            Query::variable_type("a kind's negation names nothing", "kind"),
            Query::variable_type("the receiver form", "receiver"),
        ],
        expect![[r#"
            left the branch the tag names
            - Feed
            a null is not an instance
            - ?Feed
            instanceof keeps the null too
            - ?Feed
            a kind's negation names nothing
            - string
            the receiver form
            - Square
        "#]],
    );
}
