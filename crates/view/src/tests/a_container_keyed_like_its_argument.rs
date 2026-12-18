//! A branch that hands back a container keyed the way an argument was, holding a type the
//! declaration names: `preg_replace()`'s `array<K, string>|null` beside
//! `@param string|array<K, string> $subject`.
//!
//! The key half of a container's element, and the one `docs/08-types.md` recorded as missing: `K`
//! is bound by the subject's *keys*, so lowered as written it was a name nothing declares, and the
//! branch -- and with it the whole conditional -- answered nothing. The rows are the four-arm probe
//! from that note, with the conditional on both sides of the template and a nested chain beside
//! them.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_key_template_an_argument_binds_keys_the_container_that_comes_back() {
    check_view(
        r#"
//- /src/replace.php
<?php
/**
 * @template K of array-key
 * @param string|array<K, string> $subject
 * @return ($subject is string ? string|null : array<K, string>|null)
 */
function replace(string $pattern, array|string $subject): array|string|null {}

/**
 * @template K of array-key
 * @param string|array<K, string> $subject
 * @return ($subject is array ? array<K, string>|null : string|null)
 */
function replace_first(string $pattern, array|string $subject): array|string|null {}

/**
 * @template K of array-key
 * @param string|array<K, scalar|Stringable|null> $subject
 * @return ($subject is string ? string : (
 *   $subject is array ? array<K, string> : string|array<K, string>
 * ))
 */
function strrep(string $search, array|string $subject): array|string {}

//- /src/Runner.php
<?php
namespace App;

class Runner
{
    /**
     * @param array<string, string> $byName
     * @param list<int> $numbers
     */
    public function go(string $text, array $byName, array $numbers, array $any): void
    {
        $s@string@tring = replace('/a/', $text);
        $n@named@amed = replace('/a/', $byName);
        $f@first@irst = replace_first('/a/', $byName);
        $l@list@ist = strrep('a', $numbers);
        $a@any@ny = strrep('a', $any);
        $t@text@ext = strrep('a', $text);
    }
}
"#,
        &[
            Query::variable_type("a string subject takes the string branch", "string"),
            Query::variable_type("keyed by string, the template in the else", "named"),
            Query::variable_type("keyed by string, the template in the then", "first"),
            Query::variable_type("a list keyed by int, through a chain", "list"),
            Query::variable_type("an array nothing describes keeps any key", "any"),
            Query::variable_type("a string through the chain", "text"),
        ],
        expect![[r#"
            a string subject takes the string branch
            - ?string
            keyed by string, the template in the else
            - ?array<string, string>
            keyed by string, the template in the then
            - ?array<string, string>
            a list keyed by int, through a chain
            - array<int, string>
            an array nothing describes keeps any key
            - array<int|string, string>
            a string through the chain
            - string
        "#]],
    );
}
