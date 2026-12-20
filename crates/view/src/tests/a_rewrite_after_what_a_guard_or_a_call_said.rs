//! A value written again after something said what it was, where the something is ranked past the
//! write.
//!
//! A leaving guard is ranked where its whole `if` ends, so `if (!$entry) { continue; } else {
//! $entry = $entry['code']; }` read the code below it as the array the guard proved, past the write
//! that took the key out -- and `echo` of it was an array printed as `Array`. A call that fills a
//! value by reference is the other half: `sort($tags); if ($short) { $tags = 'a'; } else { $tags =
//! 'b'; }` kept what `sort` leaves over both strings. And a superglobal is bound before any line
//! runs, so an element written into it does not create it: `$_GET[$key] = [...]` made every later
//! `$_GET['page']` the array that one element was given.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_rewrite_after_what_a_guard_or_a_call_said() {
    check_view(
        r#"
//- /src/catalog.php
<?php
namespace Shelf;

/** @return array{code: int, label: string}|false */
function lookup(string $name) { return false; }

function guarded(string $name): void
{
    $entry = lookup($name);
    if (!$entry) {
        return;
    } else {
        $entry = $entry['code'];
    }
    $g@guarded@uarded = $entry;
}

/** @param list<string> $tags */
function sorted(array $tags, bool $short): void
{
    sort($tags);
    if ($short) {
        $tags = 'a';
    } else {
        $tags = 'b';
    }
    $s@sorted@orted = $tags;
}

function superglobal(int $page): void
{
    if ($page) {
        foreach ($_GET as $key => $value) {
            if (is_array($value)) {
                $_GET[$key] = [$page => array_shift($value)];
                break;
            }
        }
    }
    $p@page@age = $_GET['page'];
}
"#,
        &[
            Query::variable_type(
                "the arm a leaving guard comes out of writes again",
                "guarded",
            ),
            Query::variable_type("both arms write after the call that sorted", "sorted"),
            Query::variable_type("an element written into a superglobal", "page"),
        ],
        expect![[r#"
            the arm a leaving guard comes out of writes again
            - int
            both arms write after the call that sorted
            - non-falsy-string
            an element written into a superglobal
            - string|array
        "#]],
    );
}
