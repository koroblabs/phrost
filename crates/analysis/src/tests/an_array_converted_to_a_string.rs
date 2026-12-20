//! An array where PHP converts the value to a string: `Array to string conversion`, a warning, and
//! the word `Array` in the output. Every place below was run against PHP 8.6.1 -- interpolation, a
//! heredoc, `.`, both sides of `.=`, a `(string)` cast, `echo` and `<?=`. A union holding an array is
//! asked for as `possibly-array-to-string`, and so is an array that may be null, which converts to
//! the empty string on the paths that hand one.

use expect_test::expect;

use super::diagnostics::{check, check_asked_for};

const FIXTURE: &str = r#"
//- /src/app.php
<?php

final class Ledger
{
    /** @var list<string> */
    private array $lines = [];

    /** @param array<string, int> $totals */
    public function render(array $totals, string $title, ?array $notes, string|array $tag, iterable $rows, mixed $any, ?string $memo, int $count): string
    {
        $out = "Totals: $totals\n";
        $out .= 'Lines: ' . $this->lines;
        $out .= $totals;
        $out .= (string) $totals;
        $out .= <<<TXT
          Heading: $title
          Body: {$totals}
          TXT;
        echo $totals, $title;
        $out .= "kept: $title {$totals['net']} $memo $count";
        $out .= 'notes: ' . $notes;
        $out .= 'tag: ' . $tag;
        $out .= 'rows: ' . $rows . $any;
        $seen = [$title];
        $seen .= ' and more';
        ?>
        <p><?= $totals ?></p>
        <?php
        return $out;
    }
}
"#;

#[test]
fn an_array_is_reported_wherever_php_converts_it() {
    check(
        FIXTURE,
        expect![[r#"
            11:25-11:32 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            12:29-12:41 warning [array-to-string] array<int, string> is converted to a string, which prints `Array`
            13:17-13:24 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            14:26-14:33 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            17:18-17:25 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            19:14-19:21 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            25:9-25:14 warning [array-to-string] array{0: string} is converted to a string, which prints `Array`
            27:16-27:23 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
        "#]],
    );
}

#[test]
fn a_union_holding_an_array_or_an_array_that_may_be_null_is_asked_for() {
    check_asked_for(
        FIXTURE,
        &["possibly-array-to-string"],
        expect![[r#"
            11:25-11:32 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            12:29-12:41 warning [array-to-string] array<int, string> is converted to a string, which prints `Array`
            13:17-13:24 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            14:26-14:33 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            17:18-17:25 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            19:14-19:21 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
            21:29-21:35 warning [possibly-array-to-string] ?array may be an array, and converted to a string it prints `Array`
            22:27-22:31 warning [possibly-array-to-string] string|array may be an array, and converted to a string it prints `Array`
            25:9-25:14 warning [array-to-string] array{0: string} is converted to a string, which prints `Array`
            27:16-27:23 warning [array-to-string] array<string, int> is converted to a string, which prints `Array`
        "#]],
    );
}
