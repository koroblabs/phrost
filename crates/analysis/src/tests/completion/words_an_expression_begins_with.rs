//! The words of the language an expression, a `new` and a statement begin with.
//!
//! `return $ok ? 3 : NU` offered `number_format` and never `NULL`, and `new sel` offered every class
//! beginning with those letters and never `self` -- the lists held names from the catalog and the
//! statement keywords, and nothing else. The values follow the case of the first letter typed,
//! because a project writes them one way throughout and Drupal's way is `NULL`; the relative names
//! are offered only inside a class that has each.

use expect_test::expect;

use crate::tests::{Query, check};

#[test]
fn a_value_is_offered_in_the_case_its_first_letter_was_typed() {
    check(
        r#"
//- /src/Gauge.php
<?php
namespace App;

final class Gauge
{
    public function read(bool $ok): ?int
    {
        return $ok ? 3 : NU@here@
    }
}
"#,
        &[Query::completion("an operand begun in capitals", "here")],
        expect![[r#"
            an operand begun in capitals
            - NULL [keyword]
            - ... and the client must ask again
            - accepting the first leaves `return $ok ? 3 : NULL`
        "#]],
    );
}

#[test]
fn a_new_inside_a_class_offers_the_classes_it_names_relatively() {
    check(
        r#"
//- /src/Gauge.php
<?php
namespace App;

class Meter {}

final class Gauge extends Meter
{
    public static function make(): static
    {
        return new se@here@
    }
}
"#,
        &[Query::completion("after new", "here")],
        expect![[r#"
            after new
            - self [keyword]
            - ... and the client must ask again
            - accepting the first leaves `return new self`
        "#]],
    );
}

#[test]
fn parent_starts_a_statement_only_in_a_class_that_extends_one() {
    check(
        r#"
//- /src/Gauge.php
<?php
namespace App;

class Meter
{
    public function __construct() {}
}

final class Gauge extends Meter
{
    public function __construct()
    {
        par@here@
    }
}

//- /src/Dial.php
<?php
namespace App;

final class Dial
{
    public function __construct()
    {
        par@alone@
    }
}
"#,
        &[
            Query::completion("in a class that extends one", "here"),
            Query::completion("in a class that extends nothing", "alone"),
        ],
        expect![[r#"
            in a class that extends one
            - parent [keyword]
            - ... and the client must ask again
            - accepting the first leaves `parent`
            in a class that extends nothing
            - (nothing offered)
        "#]],
    );
}

#[test]
fn no_value_is_offered_after_instanceof() {
    check(
        r#"
//- /src/Gauge.php
<?php
namespace App;

final class Gauge
{
    public function read(object $value): bool
    {
        return $value instanceof nu@here@
    }
}
"#,
        &[Query::completion("after instanceof", "here")],
        expect![[r#"
            after instanceof
            - (nothing offered)
        "#]],
    );
}
