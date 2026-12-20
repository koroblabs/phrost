//! A flag handed to a constructor deciding what the instance holds.
//!
//! `new \RecursiveDirectoryIterator($dir, \FilesystemIterator::SKIP_DOTS)` yields `SplFileInfo` and
//! the same call with `CURRENT_AS_PATHNAME` yields the pathname, and nothing a parameter's type says
//! can bind that: the template turns on the *value* of an `int`. The declaration says it with a
//! conditional `@return` on the constructor, read for the `new` the way a method's is read for its
//! call -- the flag written as a class's constant, or left out for a default naming `self::`.

use expect_test::expect;

use super::{Query, check_view};

const FIXTURE: &str = r#"
//- /src/Walker.php
<?php
namespace App;

const AS_NOTHING = 0;

final class Entry
{
    public function path(): string {}
}

/**
 * @template-covariant TKey of string = string
 * @template-covariant TEntry of string|Entry = string|Entry
 */
class Walker
{
    public const AS_ENTRY = 0;
    public const AS_PATH = 32;
    public const QUIET = 4096;
    public const QUIETLY = self::QUIET | AS_NOTHING;
    public const PATHS = (self::AS_PATH | Walker::QUIET);

    /**
     * @return ($flags is int-mask<4096> ? Walker<string, Entry> : Walker<string, string>)
     */
    public function __construct(string $root, int $flags = self::AS_ENTRY | self::QUIET) {}

    /** @return TEntry */
    public function first(): string|Entry {}
}

class DeepWalker extends Walker {}

function run(string $root, int $flags): void
{
    $l@left@eft = (new Walker($root))->first();
    $q@quiet@uiet = (new Walker($root, Walker::QUIET))->first();
    $p@path@ath = (new Walker($root, \App\Walker::AS_PATH | Walker::QUIET))->first();
    $u@unread@nread = (new Walker($root, $flags))->first();
    $d@deep@eep = (new DeepWalker($root))->first();
    $k@kept@ept = (new Walker($root, Walker::QUIETLY))->first();
    $p@paths@s = (new Walker($root, Walker::PATHS))->first();
}
"#;

#[test]
fn the_flag_a_new_is_given_settles_the_constructors_return() {
    check_view(
        FIXTURE,
        &[
            Query::variable_type("flags left out, default names self::", "left"),
            Query::variable_type("a class constant written", "quiet"),
            Query::variable_type("a set of class constants with the other bit", "path"),
            Query::variable_type("flags nothing can read", "unread"),
            Query::variable_type("a subclass the branch does not name", "deep"),
            Query::variable_type("a constant whose value is flags", "kept"),
            Query::variable_type("a constant whose value has the other bit", "paths"),
        ],
        expect![[r#"
            flags left out, default names self::
            - Entry
            a class constant written
            - Entry
            a set of class constants with the other bit
            - string
            flags nothing can read
            - string|Entry
            a subclass the branch does not name
            - string|Entry
            a constant whose value is flags
            - Entry
            a constant whose value has the other bit
            - string
        "#]],
    );
}
