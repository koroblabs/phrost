//! A string typed by two refinements at once is the stronger of them to every check.
//!
//! Symfony's `Uid` declares `@phpstan-var non-empty-string&non-decimal-int-string`, which read as
//! `non-empty-string&string` once mago 1.61 knew the second word. Left an intersection, a
//! conditional return asking whether its subject `is string` could not tell, and nine `string`
//! parameters on Symfony were handed `string|array` -- a real class beside the string the next case
//! down keeps being one. The assignment of a plain `string` is reported, as it is to a plain
//! `non-empty-string`; only what the message names changed.
//!
//! The conditional is written in the fixture because the harness carries no prelude; it is the
//! prelude's own `str_replace()` signature.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_conditional_return_reads_a_string_typed_twice_as_a_string() {
    check(
        r#"
//- /src/functions.php
<?php
/**
 * @param string|array<string> $subject
 * @return ($subject is string ? string : array<string>)
 */
function replace_in(string|array $subject) { return $subject; }

function length(string $text): int { return 0; }

//- /src/Uid.php
<?php
final class Uid
{
    /** @phpstan-var non-empty-string&non-decimal-int-string */
    private string $uid = 'x';

    public function set(string $raw): void
    {
        $this->uid = $raw;
    }

    public function hex(): int
    {
        return length(replace_in($this->uid));
    }
}
"#,
        expect![[r#"
            9:22-9:26 error [incompatible-assignment] Uid::$uid takes non-empty-string, and this is string
        "#]],
    );
}
