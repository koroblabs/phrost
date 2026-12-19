//! `self` in an attribute written above a class is that class.
//!
//! PHP evaluates `#[Worker(id: self::NAME)]` against the class it decorates, and a Drupal plugin
//! names its own id that way. Which class an offset is in was read off the braces alone -- right
//! for an anonymous class, whose constructor arguments belong to the scope of the `new` -- so the
//! attribute above a named class sat in no class at all, and its `self::` reached nothing.

use expect_test::expect;

use crate::tests::{Query, check};

const FIXTURE: &str = r#"
//- /src/Sweeper.php
<?php
namespace App;

#[\Attribute]
final class Worker
{
    public function __construct(public string $id) {}
}

#[Worker(id: self::N@above@AME)]
final class Sweeper
{
    public const NAME = 'sweeper';
}
"#;

#[test]
fn self_in_an_attribute_above_a_class_is_the_class() {
    check(
        FIXTURE,
        &[Query::goto("the class's own constant", "above")],
        expect![[r#"
            the class's own constant
            - const App\Sweeper::NAME @ src/Sweeper.php 13:18-13:22 (full 13:5-13:35)
        "#]],
    );
}
