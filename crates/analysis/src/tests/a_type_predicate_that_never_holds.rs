//! A type predicate no value of the subject's type can pass, asked for.

use expect_test::expect;

use super::diagnostics::check_asked_for;

#[test]
fn a_predicate_every_alternative_refuses_is_reported_and_one_that_may_hold_is_not() {
    // Reported: an `int` a `gettype()` arm proved, asked `is_string`; a declared `int|float` asked
    // `is_array`. Quiet: a `?string` asked `is_null`, a `mixed`, an object asked `is_callable`
    // (it may declare `__invoke`), a template parameter, the always-true side, and a predicate outside the arm.
    check_asked_for(
        r#"
//- /stubs/core.php  stub
<?php
function gettype(mixed $value): string {}
function is_string(mixed $value): bool {}
function is_int(mixed $value): bool {}
function is_array(mixed $value): bool {}
function is_null(mixed $value): bool {}
function is_callable(mixed $value, bool $syntax_only = false, &$callable_name = null): bool {}

//- /src/app.php
<?php
class Thing {}

/** @template T */
final class Box
{
    /** @param ?T $value */
    public function has($value): bool
    {
        return is_string($value);
    }
}

function run(int|string $v, int|float $n, ?string $s, mixed $m, Thing $t): void
{
    switch (gettype($v)) {
        case 'integer':
            echo is_string($v) ? 'string' : 'int';
            break;
    }
    echo is_array($n) ? 1 : 0;
    echo is_null($s) ? 1 : 0;
    echo is_int($m) ? 1 : 0;
    echo is_callable($t) ? 1 : 0;
    echo is_int($n) ? 1 : 0;
    echo is_string($v) ? 1 : 0;
}
"#,
        &["impossible-type-check"],
        expect![[r#"
            18:18-18:31 warning [impossible-type-check] this is always false: the value is int here, which is_string() never accepts
            21:10-21:22 warning [impossible-type-check] this is always false: the value is int|float here, which is_array() never accepts
        "#]],
    );
}
