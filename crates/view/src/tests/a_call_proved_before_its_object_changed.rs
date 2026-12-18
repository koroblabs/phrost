//! What an assertion proved about a method's answer is stale once the same object is asked to do
//! something: `assertFalse($settings->get('icon')); $settings->put('icon', 'x');` and the next
//! `get('icon')` is not the `false` it was. A call proved stale only by a method declared `void`,
//! PHPStan's rule, so a getter between keeps it; and only by one control may come from, so a call
//! in a branch that leaves keeps it too.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_void_call_on_the_object_forgets_what_its_methods_answered() {
    check_view(
        r#"
//- /src/a.php
<?php
/** @psalm-assert false $value */
function assertFalse(mixed $value): void {}
class Store {
    public function get(string $key): mixed { return null; }
    public function put(string $key, mixed $value): void {}
    public function has(string $key): bool { return true; }
}
function changed(Store $s): void {
    assertFalse($s->get('a'));
    $s->put('a', 'x');
    $x@changed@ = $s->get('a');
}
function asked(Store $s): void {
    assertFalse($s->get('a'));
    $s->has('a');
    $x@asked@ = $s->get('a');
}
function left(Store $s, bool $c): void {
    assertFalse($s->get('a'));
    if ($c) {
        $s->put('a', 'x');
        return;
    }
    $x@left@ = $s->get('a');
}
function another(Store $s, Store $t): void {
    assertFalse($s->get('a'));
    $t->put('a', 'x');
    $x@another@ = $s->get('a');
}
"#,
        &[
            Query::variable_type("a void call between", "changed"),
            Query::variable_type("a getter between", "asked"),
            Query::variable_type("a void call in a branch that leaves", "left"),
            Query::variable_type("a void call on another object", "another"),
        ],
        expect![[r#"
            a void call between
            - mixed
            a getter between
            - false
            a void call in a branch that leaves
            - false
            a void call on another object
            - false
        "#]],
    );
}
