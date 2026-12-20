//! A replace function handed a subject that can be no array returns a string.
//!
//! Every one of them is declared `($subject is array ? array<K, string> : string)` -- the stub set
//! asked `is string` first, and is changed here, see its README -- and a union of kinds answered no
//! kind test at all, so `string|false` read as maybe an array. PHP 8.6.1 converts a `false`, a
//! `null`, an `int` and a `Stringable` alike and hands back a string. A subject that may be an array
//! keeps both arms, and one nothing is known about is the `mixed` PHPStan's benevolent union reads
//! -- and so is one declared `mixed` beside a class, `@return mixed|Settings`, which says no more.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_replace_over_a_subject_that_is_no_array() {
    check_view(
        r#"
//- /stubs/replace.php  stub
<?php
/**
 * @template K of array-key
 * @param string|array<K, scalar|Stringable|null> $subject
 * @return ($subject is array ? array<K, string> : string)
 */
function str_replace(array|string $search, array|string $replace, string|array $subject): string|array {}

/**
 * @template K of array-key
 * @param string|array<K, scalar|Stringable|null> $subject
 * @return ($subject is array ? array<K, string> : string)
 */
function str_ireplace(array|string $search, array|string $replace, string|array $subject): string|array {}

/**
 * @template K of array-key
 * @param string|array<K, scalar|Stringable|null> $subject
 * @return ($subject is array ? array<K, string>|null : string|null)
 */
function preg_replace(string|array $pattern, string|array $replacement, string|array $subject): string|array|null {}

//- /src/paths.php
<?php
namespace Paths;

final class Slug
{
    public function __toString(): string { return 'a/b'; }
}

/** @return mixed|Slug */
function setting(string $key): mixed {}

function clean(string|false $path, Slug $slug, int $count, string|array $either, mixed $any): void
{
    $m@mostly@ostly = str_replace('a', 'b', setting('k'));
    $f@lookup@alse = str_replace('a', 'b', $path);
    $s@slug@lug = preg_replace('/a/', 'b', $slug);
    $i@count@nt = str_ireplace('a', 'b', $count);
    $e@either@ither = preg_replace('/a/', 'b', $either);
    $a@any@ny = str_replace('a', 'b', $any);
}
"#,
        &[
            Query::variable_type("a string or false", "lookup"),
            Query::variable_type("a Stringable", "slug"),
            Query::variable_type("an int", "count"),
            Query::variable_type("a string or an array", "either"),
            Query::variable_type("nothing known", "any"),
            Query::variable_type("mixed beside a class", "mostly"),
        ],
        expect![[r#"
            a string or false
            - string
            a Stringable
            - ?string
            an int
            - string
            a string or an array
            - array<int|string, string>|string|null
            nothing known
            - mixed
            mixed beside a class
            - mixed
        "#]],
    );
}
