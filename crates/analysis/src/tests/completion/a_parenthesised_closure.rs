//! What `(fn () => ...)->` and `(function () { ... })->` offer: `Closure`'s own methods.
//!
//! The way PHP reaches into another object -- `(fn () => get_object_vars($this))->call($object)`
//! -- and the scanner refused a closure in parentheses for a good reason, its value is not the
//! expression after the `=>`. Refused, it offered nothing, while goto on the same `call` went to
//! `Closure::call`. The value is a `Closure` whatever the body returns, so that is the receiver.

use expect_test::expect;

use crate::tests::{Query, check};

#[test]
fn a_parenthesised_closure_offers_closures_methods() {
    check(
        r#"
//- /stubs/Closure.php
<?php
final class Closure
{
    public function call(object $newThis, mixed ...$args): mixed {}

    public function bindTo(?object $newThis): ?Closure {}
}

//- /src/Peek.php
<?php
namespace App;

final class Peek
{
    public function fields(object $target): array
    {
        return (fn () => get_object_vars($this))->@here@
    }
}
"#,
        &[Query::completion("after an arrow function", "here")],
        expect![[r#"
            after an arrow function
            - bindTo [method]  : ?Closure  writes `(|)`
            - call [method]  : mixed  writes `(|)`
            - accepting the first leaves `return (fn () => get_object_vars($this))->bindTo`
        "#]],
    );
}
