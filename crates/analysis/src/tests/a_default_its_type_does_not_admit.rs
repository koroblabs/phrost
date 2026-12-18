//! A literal default the declared type does not admit -- `public int $limit = 'ten'` --
//! is a fatal when PHP compiles the declaration, before anything runs.
//!
//! Only literals: a constant expression is evaluated later and checked then. An int where a float
//! is declared is converted, a sign keeps a number a number, and a parameter's `= null` makes its
//! type implicitly nullable (deprecated since 8.4) rather than refusing it. A property's does not.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_literal_default_of_another_type_is_refused() {
    check(
        r#"
//- /src/app.php
<?php
namespace App;

final class Limits
{
    public const int MAX = 'many';
    public const LOOSE = 'x';
    public const float RATIO = 3;
    public const int FROM = self::MAX;

    public int $limit = 'ten';
    public ?string $label = 5;
    public int $count = null;
    public int|string $either = 1.5;
    public bool $flag = -1;

    public float $ratio = 1;
    public ?int $none = null;
    public array $rows = [];
    public float $below = -2;
    public mixed $any = 'x';
    public int $shifted = 1 << 3;

    public function f(int $page = 'one', int $size = null, self $at = 'now'): void
    {
    }
}

function g(string $glue = 1, iterable $items = [], callable $then = 'strlen'): void
{
}
"#,
        expect![[r#"
            6:22-6:25 error [refused-declaration] Cannot use string as the value of MAX, which its declared type does not admit
            11:16-11:22 error [refused-declaration] Cannot use string as the default of $limit, which its declared type does not admit
            12:20-12:26 error [refused-declaration] Cannot use int as the default of $label, which its declared type does not admit
            13:16-13:22 error [refused-declaration] Cannot use null as the default of $count, which its declared type does not admit
            14:23-14:30 error [refused-declaration] Cannot use float as the default of $either, which its declared type does not admit
            15:17-15:22 error [refused-declaration] Cannot use int as the default of $flag, which its declared type does not admit
            24:27-24:32 error [refused-declaration] Cannot use string as the default of $page, which its declared type does not admit
            24:65-24:68 error [refused-declaration] Cannot use string as the default of $at, which its declared type does not admit
            29:19-29:24 error [refused-declaration] Cannot use int as the default of $glue, which its declared type does not admit
        "#]],
    );
}
