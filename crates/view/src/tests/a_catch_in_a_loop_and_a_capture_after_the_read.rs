//! Two ways a name's writes went unread.
//!
//! A `catch` binding a name inside a loop: the clause is a write the code after the loop may have
//! come by, and only a `try` on the statements leading to the read was looked at, so `$failure`
//! below the loop read as the `null` written above it -- and `throw $failure` as throwing nothing.
//!
//! And a closure that captures a name by reference, which made *every* assignment to it unseen --
//! including the ones above the closure, where it does not exist yet to have written anything. The
//! parameter's type came back, and unpacking an `explode()` read as unpacking a string.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_catch_in_a_loop_and_a_capture_after_the_read() {
    check_view(
        r#"
//- /stubs/string.php  stub
<?php
/** @return list<string> */
function explode(string $separator, string $string): array {}

//- /src/retry.php
<?php
namespace Retry;

class Failure extends \Exception {}

function attempt(callable $run, int $tries): void
{
    $failure = null;
    while ($tries--) {
        try {
            $run();
        } catch (Failure $failure) {
        }
    }
    $f@failure@ailure = $failure;
}

/** @param string $path */
function walk($path): void
{
    $parts = explode('.', $path);
    $copied = [...$parts];
    $p@parts@arts = $parts;
    $next = function () use (&$parts) {
        $parts = [];
    };
}
"#,
        &[
            Query::variable_type("a clause in a loop that falls through", "failure"),
            Query::variable_type("read above the closure that captures it", "parts"),
        ],
        expect![[r#"
            a clause in a loop that falls through
            - ?Failure
            read above the closure that captures it
            - array<int, string>
        "#]],
    );
}
