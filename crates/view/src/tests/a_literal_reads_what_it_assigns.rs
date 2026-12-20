//! The entries of an array literal are read where PHP evaluates them, inside the literal.
//!
//! Read from the start of the assignment holding it, an entry did not see a variable an earlier
//! entry assigns -- `[$name = trim($raw), strtoupper($name)]` -- and the guard around a write
//! that replaces a property with a literal of itself read as stale inside that very write.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn an_entry_sees_what_an_earlier_one_assigned_and_a_guard_outlives_the_write_it_is_inside() {
    check_view(
        r#"
//- /stubs/string.php
<?php
/**
 * @param string|array<string> $search
 * @param string|array<string> $replace
 * @param string|array<string> $subject
 * @return ($subject is string ? string : array<string>)
 */
function str_replace(array|string $search, array|string $replace, array|string $subject): string|array {}

//- /src/Names.php
<?php
namespace Yard;

final class Names
{
    /** @var string[]|string */
    public $aliases;

    public function candidates(string $file, string $prefix): void
    {
        $c@candidates@andidates = [
            $plain = str_replace('/', '\\', $file),
            str_replace('\\', '_', $plain),
        ];
        if (is_string($this->aliases)) {
            $this->aliases = [$this->aliases];
            $a@aliases@liases = $this->aliases;
        }
    }
}
"#,
        &[
            Query::variable_type("an entry reading an earlier entry's write", "candidates"),
            Query::variable_type("a literal of the guarded property", "aliases"),
        ],
        expect![[r#"
            an entry reading an earlier entry's write
            - array{0: string, 1: string}
            a literal of the guarded property
            - array{0: string}
        "#]],
    );
}
