//! A `for` loop's condition holds over its body and its step, which runs after the body.
//!
//! `for ($c = $n->up; $c !== null; $c = $c->up)` writes the step between the condition's text and
//! the body's, and ranked by position the step's write looked newer than the test. The step itself
//! is guarded too -- unless the body writes the value, which the step would then read.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_for_condition_narrows_the_body_and_the_step() {
    check_view(
        r#"
//- /src/Twig.php
<?php
namespace App;

class Twig
{
    public ?Twig $stem = null;
}

//- /src/Climb.php
<?php
namespace App;

final class Climb
{
    public function body(Twig $t): void
    {
        for ($c = $t->stem; $c !== null; $c = $c->stem) {
            $b@body@ody = $c;
        }
    }

    public function step(Twig $t): void
    {
        for ($c = $t->stem; $c !== null; $s = $c@step@, $c = $c->stem) {
        }
    }

    public function written(Twig $t): void
    {
        for ($c = $t->stem; $c !== null; $w = $c@written@, $c = $c->stem) {
            $c = $t->stem;
        }
    }
}
"#,
        &[
            Query::variable_type("in the body", "body"),
            Query::variable_type("in the step", "step"),
            Query::variable_type("the body wrote it", "written"),
        ],
        expect![[r#"
            in the body
            - Twig
            in the step
            - Twig
            the body wrote it
            - ?Twig
        "#]],
    );
}
