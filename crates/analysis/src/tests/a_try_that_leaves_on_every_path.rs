//! A `try` whose body and every clause leave, as the branch of a guard.
//!
//! `if ($base === null) { try { return parse($s); } catch (Bad) { throw ...; } }` falls through on
//! no path: the body returns, and what it throws is either caught by a clause that throws in turn or
//! leaves past the clauses. Reading every `try` as one that may fall through kept the guarded value
//! nullable below the `if`.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_guard_whose_branch_is_a_try_that_always_leaves_narrows() {
    check(
        r#"
//- /src/stubs.php
<?php
class Exception {}
class LogicException extends Exception {}

//- /src/Base.php
<?php
namespace App;

final class Base {}

function base(Base $b): Base { return $b; }
function parse(string $s): Base { return new Base(); }

function caught(string $s, ?Base $b): Base
{
    if ($b === null) {
        try {
            return parse($s);
        } catch (\LogicException) {
            throw new \LogicException();
        }
    }
    return base($b);
}

function finallyLeaves(string $s, ?Base $b): Base
{
    if ($b === null) {
        try {
            $s = '';
        } finally {
            return parse($s);
        }
    }
    return base($b);
}

function aClauseFallsThrough(string $s, ?Base $b): Base
{
    if ($b === null) {
        try {
            return parse($s);
        } catch (\LogicException) {
            $s = '';
        }
    }
    return base($b);
}
"#,
        expect![[r#"
            42:17-42:19 warning [possibly-null-argument] $b takes \App\Base, and this may be null
        "#]],
    );
}
