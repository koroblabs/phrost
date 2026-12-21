//! A loop that writes a name from its own value hands the next pass whatever that write made of
//! it: `$text = clean($text)` at the bottom of a pass, with a `?string` return, reaches the top of
//! the next one as a `?string`. Read one pass ahead and no further, and not where something later
//! in the pass has the last word -- a test of the name, another write of it, the loop's own
//! condition -- or where the loop rebinds the name every pass.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn what_a_pass_wrote_reaches_the_reads_above_it_on_the_next() {
    check(
        r#"
//- /src/clean.php
<?php
function clean(string $text): ?string { return $text === '' ? null : $text; }
function width(string $text): int { return $text === '' ? 0 : 1; }

function handed_on(string $text, array $rules): void
{
    foreach ($rules as $rule) {
        echo width($text);
        $text = clean($text);
    }
}

function tested_below(string $text, array $rules): void
{
    foreach ($rules as $rule) {
        echo width($text);
        $text = clean($text);
        if ($text === null) {
            return;
        }
    }
}

function written_again(string $text, array $rules): void
{
    foreach ($rules as $rule) {
        echo width($text);
        $text = clean($text);
        $text = (string) $text;
    }
}

function rebound(array $lines): void
{
    foreach ($lines as $line) {
        echo width($line);
        $line = clean($line);
    }
}

function until_empty(string $text): void
{
    do {
        echo width($text);
        $text = clean($text);
    } while ($text !== null);
}
"#,
        expect![[r#"
            8:20-8:25 warning [possibly-null-argument] $text takes string, and this may be null
            9:23-9:28 warning [possibly-null-argument] $text takes string, and this may be null
        "#]],
    );
}
