//! `[]` written out is the empty array, `array{}`, and not the bare `array` it used to read as.
//!
//! Read bare, every literal that starts a collection said nothing about it, and the writes after it
//! were what the type came from -- or, where nothing folded them in, nothing was. Read as `array{}`
//! it says exactly what was written, which is right only while everything that can fill the name is
//! read beside it: a slot write, a call that may have filled it by reference, a loop carrying a
//! write round. Each test below is one of those, and the last is the shape where nothing can see
//! the write and the literal falls back to `array`, which is the most it can claim.

use expect_test::expect;

use crate::tests::{Query, check};

const FIXTURE: &str = r#"
//- /src/A.php
<?php
namespace App;

final class Row
{
    public int $stamp = 0;
    public ?Row $parent = null;
}

/** @param-out array<string, string> $into */
function fill_pairs(string $raw, ?array &$into): void {}

/** @param list<Row> $rows */
function run(array $rows, bool $flag, string $raw): void
{
    $found = [];
    $a@alone@ = $found;

    $out = [];
    foreach ($rows as $row) {
        $out[] = $row;
    }
    $b@looped@ = $out;

    $pairs = [];
    if ($flag) {
        fill_pairs($raw, $pairs);
    }
    $c@maybe_filled@ = $pairs;

    $best = [];
    foreach ($rows as $row) {
        $stamp = $row->stamp;
        if ($stamp > 3) {
            $best = ['stamp' => $stamp];
        }
    }
    $d@carried@ = $best;

    $into = [];
    foreach ([[1], [2]] as $into[]) {
    }
    $e@foreach_slot@ = $into;

    $slots = [];
    [$slots['a'], $slots['b']] = [1, 2];
    $f@destructured@ = $slots;

    $card = ['name' => 'x'];
    $card['extra'] = [];
    if ($flag) {
        $card['extra']['file'] = 'f';
    }
    $g@nested@ = $card;
}
"#;

#[test]
fn the_empty_array_is_read_beside_what_can_fill_it() {
    check(
        FIXTURE,
        &[
            Query::hover("the literal alone is the empty array", "alone"),
            Query::hover(
                "a loop that appends grows a list of what it appends",
                "looped",
            ),
            Query::hover(
                "a call that may have filled it by reference joins what it leaves",
                "maybe_filled",
            ),
            Query::hover(
                "a write the loop carries reads a name the loop writes, beside the literal",
                "carried",
            ),
            Query::hover(
                "a foreach target written through the name falls back to array",
                "foreach_slot",
            ),
            Query::hover(
                "a destructuring into its slots falls back to array",
                "destructured",
            ),
            Query::hover(
                "a slot emptied and then written through in a branch is an array",
                "nested",
            ),
        ],
        expect![[r#"
            the literal alone is the empty array
            - code: array{} $a
            - note: assigned
            a loop that appends grows a list of what it appends
            - code: Row[] $b
            - note: assigned
            a call that may have filled it by reference joins what it leaves
            - code: array<string, string> $c
            - note: assigned
            a write the loop carries reads a name the loop writes, beside the literal
            - code: array{stamp: int}|array{} $d
            - note: assigned
            a foreach target written through the name falls back to array
            - code: array $e
            - note: assigned
            a destructuring into its slots falls back to array
            - code: array $f
            - note: assigned
            a slot emptied and then written through in a branch is an array
            - code: array{name: non-falsy-string, extra: array} $g
            - note: assigned
        "#]],
    );
}

const STUBS: &str = r#"
//- /stubs/standard.php  stub
<?php
/**
 * @template K
 * @template V
 * @param array<K, V> $array
 * @return ($array is non-empty-array ? V : V|false)
 */
function end(array &$array): mixed {}
"#;

/// Appends that certainly ran leave something in the literal, so `end()` hands back an element; one
/// that may not have run is still the `false` it says. The `do` body runs before its condition is
/// tested, so what it writes ahead of anything that leaves it is as certain as the loop.
#[test]
fn what_certainly_went_into_the_empty_array_is_in_it() {
    super::diagnostics::check(
        &format!(
            r#"{STUBS}
//- /src/Notes.php
<?php
final class Note
{{
    public string $title = '';
    public ?Note $parent = null;

    public function drop(): void {{}}
}}

function sweep(Note $note, bool $flag): void
{{
    $certain = [];
    $certain[] = new Note();
    $certain[] = new Note();
    end($certain)->drop();

    $chain = [];
    do {{
        $chain[$note->title] = $note;
    }} while ($note = $note->parent);
    end($chain)->drop();

    $maybe = [];
    if ($flag) {{
        $maybe[] = new Note();
    }}
    end($maybe)->drop();
}}
"#
        ),
        expect![[r#"
            27:5-27:16 warning [possibly-false-receiver] Cannot call method drop() on Note|false
        "#]],
    );
}

/// A defaulted return whose branch is a builtin: called bare, a method declared `string|Generated`
/// is the string -- which is what a row shape built from it says, and what the empty array beside
/// it no longer hid. Given the flag, it is the union again.
#[test]
fn a_defaulted_return_can_be_a_builtin() {
    super::diagnostics::check_framework(
        r#"
//- /src/Link.php
<?php
final class Generated {}

final class Link
{
    public function render(bool $collect = FALSE): string|Generated {}
}

function takes(string $url): void {}

function row(Link $link): void
{
    takes($link->render());
    takes($link->render(TRUE));
}
"#,
        |world| {
            world
                .contracts_mut()
                .add_defaulted("Link", "render", 0, "string");
        },
        expect![[r#"
            14:11-14:30 error [incompatible-argument] $url takes string, and this is string|Generated
        "#]],
    );
}
