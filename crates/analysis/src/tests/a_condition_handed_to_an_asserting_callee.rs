//! A condition passed where a callee asserts `true` or `false`.
//!
//! `@psalm-assert true $fact` on a guard helper, or PHPUnit's `assertTrue`, says the argument held
//! once the call returns -- so `holds(null !== $a)` proves what `assert(null !== $a)` proves. Read
//! only as typing the argument itself, the tag said nothing about a condition, which is how nearly
//! every caller writes one.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn the_condition_proves_what_it_would_prove_inside_assert() {
    check(
        r#"
//- /src/Guard.php
<?php
namespace App;

final class Slot {}

final class Guard
{
    /** @psalm-assert true $fact */
    public static function holds(bool $fact, string $why): void {}

    /** @psalm-assert false $fact */
    public function refutes(bool $fact): void {}
}

/** @psalm-assert true $fact */
function ensure(bool $fact): void {}

function sum(int $a, int $b, int $c): int { return $a + $b + $c; }
function slot(Slot $s): Slot { return $s; }

function all(?int $a, ?int $b, ?int $c): int
{
    ensure(null !== $a && null !== $b && null !== $c);
    return sum($a, $b, $c);
}

function onAClass(?Slot $s): Slot
{
    Guard::holds($s instanceof Slot, 'a slot');
    return slot($s);
}

function refuted(Guard $guard, ?Slot $s): Slot
{
    $guard->refutes($s === null);
    return slot($s);
}

function named(?Slot $s): Slot
{
    Guard::holds(why: 'named', fact: $s !== null);
    return slot($s);
}

function either(?int $a, ?int $b): int
{
    ensure(null !== $a || null !== $b);
    return sum($a, $b, 0);
}
"#,
        expect![[r#"
            42:17-42:19 warning [possibly-null-argument] $s takes \App\Slot, and this may be null
            48:16-48:18 warning [possibly-null-argument] $a takes int, and this may be null
            48:20-48:22 warning [possibly-null-argument] $b takes int, and this may be null
        "#]],
    );
}
