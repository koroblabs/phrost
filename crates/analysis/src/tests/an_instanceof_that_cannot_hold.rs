//! An `instanceof` no value of the subject's type can pass -- asked for by name.
//!
//! Two classes never meet (single inheritance); a `final` class or an enum never meets anything it
//! does not already extend or implement; a scalar, a null or an array is never an instance. Two
//! interfaces, and a class beside an interface it does not implement, can always meet in a subclass
//! nobody has written yet, and stay silent -- as does a value whose class is not known.

use expect_test::expect;

use super::diagnostics::check_asked_for;

#[test]
fn an_instanceof_the_type_rules_out_is_reported() {
    check_asked_for(
        r#"
//- /src/app.php
<?php
namespace App;

interface Shape {}
interface Named {}
class Circle implements Shape {}
class Square implements Shape {}
final class Sealed {}
final class Label implements Named {}
class Open {}

function f(Circle $c, Sealed $s, Shape $shape, Open $o, int|string $scalar, Circle|Square $either, $unknown): void
{
    echo $c instanceof Square;
    echo $s instanceof Named;
    echo $shape instanceof Label;
    echo $scalar instanceof Circle;
    if ($either instanceof Circle) {
        echo $either instanceof Square;
    }

    echo $c instanceof Shape;
    echo $shape instanceof Named;
    echo $o instanceof Named;
    echo $either instanceof Square;
    echo $unknown instanceof Circle;
    echo $shape instanceof Circle;
}
"#,
        &["impossible-instanceof"],
        expect![[r#"
            14:10-14:30 warning [impossible-instanceof] this is always false: the value is Circle here, which is never a App\Square
            15:10-15:29 warning [impossible-instanceof] this is always false: the value is Sealed here, which is never a App\Named
            16:10-16:33 warning [impossible-instanceof] this is always false: the value is Shape here, which is never a App\Label
            17:10-17:35 warning [impossible-instanceof] this is always false: the value is int|string here, which is never a App\Circle
            19:14-19:39 warning [impossible-instanceof] this is always false: the value is Circle here, which is never a App\Square
        "#]],
    );
}
