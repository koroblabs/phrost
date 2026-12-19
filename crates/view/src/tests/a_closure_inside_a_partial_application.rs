//! A closure bound inside a partial application, and the value a pipe hands one.
//!
//! `$users |> array_map(fn ($u) => $u->name(), ?)` is `array_map(fn ($u) => ..., $users)`: the
//! piped value fills the one hole, so the callback's parameter is an element of it -- and lowered
//! as the closure called with the value, the callback read the whole piped list as its parameter.
//! A closure bound inside a partial application that is itself an argument belongs to the partial
//! application, whose hole nothing has filled yet, so it says nothing rather than borrowing the
//! outer call's container.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_callback_is_typed_by_the_call_its_partial_application_makes() {
    check_view(
        r#"
//- /stubs/array.php  stub
<?php
/**
 * @template V
 * @template R
 * @param callable(V): R $callback
 * @param array<array-key, V> $array
 * @return array<array-key, R>
 */
function array_map(?callable $callback, array $array, array ...$arrays): array {}

//- /src/app.php
<?php
class User { public function name(): string {} }

/**
 * @param list<User> $users
 * @param list<list<User>> $groups
 */
function run(array $users, array $groups): void
{
    $users |> array_map(function ($u) { $u@piped@; }, ?);
    array_map(array_map(function ($r) { $r@nested@; }, ?), $groups);
}
"#,
        &[
            Query::variable_type("a pipe fills the hole", "piped"),
            Query::variable_type("an unfilled hole says nothing", "nested"),
        ],
        expect![[r#"
            a pipe fills the hole
            - User
            an unfilled hole says nothing
            - (no type)
        "#]],
    );
}
