//! A property read on a union whose classes each declare it holds what each of them says.
//!
//! The owner of a member on a union is the first operand that declares it, which is the right
//! answer for goto and the wrong one for a type. php-parser's `MethodCall` declares `$name` as
//! `Identifier|Expr` and `FuncCall` as `Name|Expr`, and Symfony's `TransMethodVisitor` tests a
//! `MethodCall|FuncCall` for each: read as the first class's alone, `$node->name instanceof Name`
//! was always false.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_property_on_a_union_of_classes_is_what_each_class_declares() {
    check_view(
        r#"
//- /src/a.php
<?php
interface Node {}
class Identifier implements Node {}
class Name implements Node {}
class Expr implements Node {}
class MethodCall { /** @var Identifier|Expr */ public Node $name; public int $line; }
class FuncCall { /** @var Name|Expr */ public Node $name; public int $line; }
class Other { public string $name; }
function both(MethodCall|FuncCall $node): void {
    $a@both@ = $node->name;
}
function same(MethodCall|FuncCall $node): void {
    $b@same@ = $node->line;
}
function one(MethodCall|Other $node): void {
    $c@one@ = $node->name;
}
interface Mock {}
function intersected((Mock&MethodCall)|FuncCall $node): void {
    $d@intersected@ = $node->name;
}
/** @template T */
class Box { /** @var T */ public $value; }
class Plain { public string $value; }
/** @param Box<int>|Box<float>|Plain $box */
function boxed($box): void {
    $e@boxed@ = $box->value;
}
/** @property-read bool $name */
class Magic { public function __get(string $n): mixed {} }
class Dynamic { public function __get(string $n) {} }
function magic(MethodCall|Magic $node, MethodCall|Dynamic $other): void {
    $f@magic@ = $node->name;
    $g@dynamic@ = $other->name;
}
"#,
        &[
            Query::variable_type("each declares it differently", "both"),
            Query::variable_type("each declares it alike", "same"),
            Query::variable_type("a native and a docblock type", "one"),
            Query::variable_type("one operand an intersection", "intersected"),
            Query::variable_type("one class with two sets of arguments", "boxed"),
            Query::variable_type("a magic property", "magic"),
            Query::variable_type("an untyped __get", "dynamic"),
        ],
        expect![[r#"
            each declares it differently
            - Identifier|Expr|Name
            each declares it alike
            - int
            a native and a docblock type
            - Identifier|Expr|string
            one operand an intersection
            - Identifier|Expr|Name
            one class with two sets of arguments
            - int|float|string
            a magic property
            - Identifier|Expr|bool
            an untyped __get
            - mixed
        "#]],
    );
}
