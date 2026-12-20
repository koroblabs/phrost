//! `is_subclass_of($x, Foo::class)` -- and `is_a` told `true` -- holds for an instance of `Foo` and
//! for the *name* of a subclass, so what it leaves depends on what the value could be: a string is
//! now a `class-string<Foo>`, an object a `Foo`, and `mixed` either. PHPStan's reading, operand for
//! operand. Before, a test that admitted a name proved nothing, so `$target::tryFrom()` on a
//! reflected type name reached no class at all.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn each_kind_of_value_keeps_what_the_test_proves() {
    check_view(
        r#"
//- /src/Kiln.php
<?php
namespace App;

interface Glaze { public static function mix(): static; }
abstract class Celadon implements Glaze {}

final class Kiln
{
    /** @param class-string<Celadon> $narrow */
    public function fire(string $name, object $pot, mixed $any, int|string $either, string $narrow, \ReflectionNamedType $type, iterable|string $bag, string|Celadon|null $maybe): void
    {
        if (is_subclass_of($bag, Glaze::class)) {
            $ba@bag@g;
        }
        if (is_subclass_of($maybe, Glaze::class)) {
            $ma@maybe@ybe;
        }
        if (is_subclass_of($name, Glaze::class)) {
            $na@name@me;
            $mixed = $name::mix();
            $mi@mixed@xed;
        }
        if (is_a($name, Glaze::class, true)) {
            $na@allowed@me;
        }
        if (is_subclass_of($pot, Glaze::class)) {
            $po@pot@t;
        }
        if (is_subclass_of($any, Glaze::class)) {
            $an@any@y;
        }
        if (is_subclass_of($either, Glaze::class)) {
            $ei@either@ther;
        }
        if (is_subclass_of($narrow, Glaze::class)) {
            $na@narrow@rrow;
        }
        $target = $type->getName();
        if (!is_subclass_of($target, Glaze::class)) {
            return;
        }
        $case = $target::mix();
        $ca@case@se;
    }
}
"#,
        &[
            Query::variable_type("a string", "name"),
            Query::variable_type("a static call on it", "mixed"),
            Query::variable_type("is_a told to accept a name", "allowed"),
            Query::variable_type("an object", "pot"),
            Query::variable_type("mixed", "any"),
            Query::variable_type("an int is ruled out", "either"),
            Query::variable_type("a narrower class-string", "narrow"),
            Query::variable_type("past a bail-out", "case"),
            Query::variable_type("an iterable may be an object that passes", "bag"),
            Query::variable_type("a nullable union is taken apart first", "maybe"),
        ],
        expect![[r#"
            a string
            - class-string<Glaze>
            a static call on it
            - Glaze
            is_a told to accept a name
            - class-string<Glaze>
            an object
            - Glaze
            mixed
            - class-string<Glaze>|Glaze
            an int is ruled out
            - class-string<Glaze>
            a narrower class-string
            - class-string<Celadon>
            past a bail-out
            - Glaze
            an iterable may be an object that passes
            - class-string<Glaze>|Glaze
            a nullable union is taken apart first
            - class-string<Glaze>|Celadon
        "#]],
    );
}
