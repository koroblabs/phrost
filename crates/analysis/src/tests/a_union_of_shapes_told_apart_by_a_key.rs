//! A union of shapes told apart by what one key holds -- a tagged union -- narrowed by comparing
//! that key, the way a PHPDoc sum type is taken apart.
//!
//! Before, `$event['type'] === 'click'` said something about the slot and nothing about `$event`,
//! so a branch reading `value` read `int|string` -- both arms' slots joined -- and was refused where
//! the arm it was in holds a string.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn each_branch_reads_the_shape_its_key_selects() {
    check(
        r#"
//- /src/Tracker.php
<?php
declare(strict_types=1);
namespace App;

function label(string $text): string
{
    return $text;
}

final class Tracker
{
    /**
     * @param array{type: 'click', value: int}|array{type: 'key', value: string} $event
     */
    public function describe(array $event): string
    {
        if ($event['type'] === 'click') {
            return label($event['value']);
        }
        return label($event['value']);
    }

    /**
     * @param array{type: 'click', value: int}|array{type: 'key', value: string} $event
     */
    public function byMatch(array $event): string
    {
        return match ($event['type']) {
            'click' => label($event['value']),
            'key' => label($event['value']),
        };
    }

    /**
     * @param array{type: 'click', value: int}|array{type: 'key', value: string} $event
     */
    public function bySwitch(array $event): string
    {
        switch ($event['type']) {
            case 'key':
                return label($event['value']);
            default:
                return label($event['value']);
        }
    }
}
"#,
        expect![[r#"
            18:26-18:41 error [incompatible-argument] $text takes string, and this is int
            29:30-29:45 error [incompatible-argument] $text takes string, and this is int
            43:30-43:45 error [incompatible-argument] $text takes string, and this is int
        "#]],
    );
}
