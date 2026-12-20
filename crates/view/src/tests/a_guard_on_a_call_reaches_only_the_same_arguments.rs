//! A guard written about `$meter->read(Unit::GRAMS)` narrows that call and not `$meter->read(Unit::KG)`.
//!
//! Two occurrences of one call are one value, which is what lets `if ($form->field($name)) {
//! $form->field($name)->... }` read the second as the first. But only when they pass the same
//! arguments: a step used to carry its literal arguments and nothing else, so two calls passing
//! different constants or different variables compared equal, and the guard on one answered for
//! the other. An argument nothing names, like `$at + 1`, makes its call equal to no other occurrence.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_guard_on_a_call_reaches_only_the_same_arguments() {
    check_view(
        r#"
//- /src/Meter.php
<?php
namespace App;

final class Unit
{
    public const GRAMS = 1;
    public const KG = 2;
}

final class Meter
{
    public function read(int $unit): int|false { return $unit; }
}

//- /src/Scale.php
<?php
namespace App;

final class Scale
{
    public function weigh(Meter $meter, int $at, int $other): void
    {
        if ($meter->read(Unit::GRAMS) === false) {
            return;
        }
        if ($meter->read($at) === false) {
            return;
        }
        if ($meter->read($at + 1) === false) {
            return;
        }
        $grams = $meter->read(Unit::GRAMS);
        $kilos = $meter->read(Unit::KG);
        $same = $meter->read($at);
        $elsewhere = $meter->read($other);
        $next = $meter->read($at + 1);
        $g@grams@rams;
        $k@kilos@ilos;
        $s@same@ame;
        $e@elsewhere@lsewhere;
        $n@next@ext;
    }
}
"#,
        &[
            Query::variable_type("the same constant", "grams"),
            Query::variable_type("another constant", "kilos"),
            Query::variable_type("the same variable", "same"),
            Query::variable_type("another variable", "elsewhere"),
            Query::variable_type("an argument nothing names", "next"),
        ],
        expect![[r#"
            the same constant
            - int
            another constant
            - int|false
            the same variable
            - int
            another variable
            - int|false
            an argument nothing names
            - int|false
        "#]],
    );
}
