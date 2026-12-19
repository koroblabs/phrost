//! A method called on a union whose classes each have it returns what each of them returns.
//!
//! The owner of a member on a union is the first operand that declares it, which is right for goto
//! and wrong for a type: `(A|B)->m()` with `A::m(): int` and `B::m(): string` read as `int`. The
//! same reading a property on a union gets.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_method_on_a_union_of_classes_returns_what_each_returns() {
    check_view(
        r#"
//- /src/a.php
<?php
class A { public function m(): int {} public function same(): int {} }
class B { public function m(): string {} public function same(): int {} }
class C { public function other(): void {} }
interface Mock { public function expects(): Mock; }
/** @template T */
class Box { /** @return T */ public function get() {} }
function f(A|B $x, A|C $y, (Mock&A)|B $z): void {
    $a@each@ = $x->m();
    $b@alike@ = $x->same();
    $c@one@ = $y->m();
    $d@intersected@ = $z->m();
}
/** @param Box<int>|Box<string> $box */
function g($box): void {
    $e@arguments@ = $box->get();
}
"#,
        &[
            Query::variable_type("each returns differently", "each"),
            Query::variable_type("each returns alike", "alike"),
            Query::variable_type("one class has it", "one"),
            Query::variable_type("one operand an intersection", "intersected"),
            Query::variable_type("one class with two sets of arguments", "arguments"),
        ],
        expect![[r#"
            each returns differently
            - int|string
            each returns alike
            - int
            one class has it
            - int
            one operand an intersection
            - int|string
            one class with two sets of arguments
            - int|string
        "#]],
    );
}
