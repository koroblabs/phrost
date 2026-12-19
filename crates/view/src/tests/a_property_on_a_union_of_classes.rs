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
"#,
        &[
            Query::variable_type("each declares it differently", "both"),
            Query::variable_type("each declares it alike", "same"),
            Query::variable_type("a native and a docblock type", "one"),
        ],
        expect![[r#"
            each declares it differently
            - Identifier|Expr|Name
            each declares it alike
            - int
            a native and a docblock type
            - Identifier|Expr|string
        "#]],
    );
}
