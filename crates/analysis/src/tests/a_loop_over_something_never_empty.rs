//! A `foreach` over something that is never empty runs its body at least once, so a write every
//! pass makes is certain past the loop: `$last = null; foreach (Phase::cases() as $p) { $last = $p;
//! }` leaves a `Phase`. Never empty is a literal with something in it, a declared `non-empty-*`, and
//! the cases of an enum that has one. A `continue` before the write, a write in a branch, an enum
//! with no case and a plain `list` still leave the value from before the loop.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_write_every_pass_makes_is_certain_past_a_loop_that_runs() {
    check(
        r#"
//- /src/phases.php
<?php
enum Phase
{
    case Intake;
    case Review;
}

enum Vacant {}

final class Ticket {}

function last_phase(): Phase
{
    $last = null;
    foreach (Phase::cases() as $phase) {
        $last = $phase;
    }
    return $last;
}

function from_a_local(): Phase
{
    $last = null;
    $phases = Phase::cases();
    foreach ($phases as $phase) {
        $last = $phase;
    }
    return $last;
}

function from_a_literal(): Ticket
{
    $last = null;
    foreach ([new Ticket(), new Ticket()] as $ticket) {
        $last = $ticket;
    }
    return $last;
}

/** @param non-empty-list<Ticket> $tickets */
function declared(array $tickets): Ticket
{
    $last = null;
    foreach ($tickets as $ticket) {
        $last = $ticket;
    }
    return $last;
}

function skipped_by_continue(): Phase
{
    $last = null;
    foreach (Phase::cases() as $phase) {
        if ($phase === Phase::Intake) {
            continue;
        }
        $last = $phase;
    }
    return $last;
}

function in_a_branch(): Phase
{
    $last = null;
    foreach (Phase::cases() as $phase) {
        if ($phase === Phase::Review) {
            $last = $phase;
        }
    }
    return $last;
}

function no_cases(): Vacant
{
    $last = null;
    foreach (Vacant::cases() as $one) {
        $last = $one;
    }
    return $last;
}

/** @param list<Ticket> $tickets */
function maybe_empty(array $tickets): Ticket
{
    $last = null;
    foreach ($tickets as $ticket) {
        $last = $ticket;
    }
    return $last;
}
"#,
        expect![[r#"
            59:12-59:17 warning [possibly-null-return] a value that falls back to NULL returned where \Phase is declared
            70:12-70:17 warning [possibly-null-return] a value that falls back to NULL returned where \Phase is declared
            79:12-79:17 warning [possibly-null-return] a value that falls back to NULL returned where \Vacant is declared
            89:12-89:17 warning [possibly-null-return] ?Ticket returned where \Ticket is declared
        "#]],
    );
}

#[test]
fn a_truthy_object_and_a_write_under_a_try_do_not_count() {
    check(
        r#"
//- /src/stubs.php
<?php
interface Throwable {}
interface Traversable {}
class Exception implements Throwable {}

//- /src/feeds.php
<?php
enum Phase
{
    case Intake;
}

final class Ticket {}

final class Rejected extends \Exception {}

/** @param \Traversable<int, Ticket> $tickets */
function from_an_object(\Traversable $tickets): Ticket
{
    if (!$tickets) {
        return new Ticket();
    }
    $last = null;
    foreach ($tickets as $ticket) {
        $last = $ticket;
    }
    return $last;
}

function check_phase(Phase $phase): void
{
    if ($phase === Phase::Intake) {
        throw new Rejected();
    }
}

function under_a_try(): Phase
{
    $last = null;
    foreach (Phase::cases() as $phase) {
        try {
            check_phase($phase);
            $last = $phase;
        } catch (Rejected $e) {
        }
    }
    return $last;
}
"#,
        expect![[r#"
            21:12-21:17 warning [possibly-null-return] ?Ticket returned where \Ticket is declared
            41:12-41:17 warning [possibly-null-return] a value that falls back to NULL returned where \Phase is declared
        "#]],
    );
}
