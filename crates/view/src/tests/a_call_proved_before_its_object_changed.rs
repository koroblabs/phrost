//! What an assertion proved about a method's answer is stale once the same object is asked to do
//! something: `assertIsString($settings->get('icon')); $settings->clear('icon');` and the next
//! `get('icon')` is not the string it was. Proved stale only by a method declared `void` or
//! returning its own receiver, so a getter between keeps it; and only by one control may come from,
//! so a call in a branch that leaves keeps it too.
//!
//! A claim that the answer is one value -- `assertFalse`, `assertNull` -- is not carried past its
//! statement at all unless the value is a local: a test asserts a property null to read it again
//! after something meant to change it, and a kept null reads every such line as a call on null.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_void_call_on_the_object_forgets_what_its_methods_answered() {
    check_view(
        r#"
//- /src/a.php
<?php
/** @psalm-assert string $value */
function assertIsString(mixed $value): void {}
/** @psalm-assert false $value */
function assertFalse(mixed $value): void {}
class Store {
    public function get(string $key): mixed { return null; }
    public function put(string $key, mixed $value): void {}
    public function has(string $key): bool { return true; }
}
function changed(Store $s): void {
    assertIsString($s->get('a'));
    $s->put('a', 'x');
    $x@changed@ = $s->get('a');
}
function asked(Store $s): void {
    assertIsString($s->get('a'));
    $s->has('a');
    $x@asked@ = $s->get('a');
}
function left(Store $s, bool $c): void {
    assertIsString($s->get('a'));
    if ($c) {
        $s->put('a', 'x');
        return;
    }
    $x@left@ = $s->get('a');
}
function another(Store $s, Store $t): void {
    assertIsString($s->get('a'));
    $t->put('a', 'x');
    $x@another@ = $s->get('a');
}
function one_value(Store $s, mixed $local): void {
    assertFalse($s->get('a'));
    $x@one_value@ = $s->get('a');
    assertFalse($local);
    $y@one_value_local@ = $local;
}
"#,
        &[
            Query::variable_type("a void call between", "changed"),
            Query::variable_type("a getter between", "asked"),
            Query::variable_type("a void call in a branch that leaves", "left"),
            Query::variable_type("a void call on another object", "another"),
            Query::variable_type("one value claimed about a method's answer", "one_value"),
            Query::variable_type("one value claimed about a local", "one_value_local"),
        ],
        expect![[r#"
    a void call between
    - mixed
    a getter between
    - string
    a void call in a branch that leaves
    - string
    a void call on another object
    - string
    one value claimed about a method's answer
    - mixed
    one value claimed about a local
    - false
"#]],
    );
}
