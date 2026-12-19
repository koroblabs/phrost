//! A value assigned in an `elseif` condition whose branch leaves.
//!
//! `if ($fixed) { $code = $this->fixed(); } elseif (!$code = $this->lookup($key)) { return; }` --
//! past the chain the name holds the first branch's write or the condition's, and the condition's
//! got past only because it was truthy. That guard was read where the `else` arm ends, and an
//! `elseif` is the whole of that arm, so the arm ends where the outer `if` does: the offset read as
//! past the statement and the guard inside was never looked at. The same assignment inside a
//! braced `else` was always read right.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn the_condition_write_reaches_past_the_chain_as_what_the_guard_left() {
    check(
        r#"
//- /src/Coupons.php
<?php
namespace App;

final class Coupons
{
    /** @var array<string, list<string>> */
    private array $codes = [];

    public function first(string $key, bool $fixed): string
    {
        if ($fixed) {
            $codes = $this->codes['house'];
        } elseif (!$codes = $this->codes[$key] ?? null) {
            return '';
        }
        return $codes[0];
    }

    public function maybe(string $key, bool $fixed): string
    {
        if ($fixed) {
            $codes = $this->codes['house'] ?? null;
        } elseif (!$codes = $this->codes[$key] ?? null) {
            return '';
        }
        return $codes[0];
    }
}
"#,
        expect![[r#"
            26:16-26:22 warning [possibly-null-subscript] Cannot read element '0' of ?array<int, string>
        "#]],
    );
}
