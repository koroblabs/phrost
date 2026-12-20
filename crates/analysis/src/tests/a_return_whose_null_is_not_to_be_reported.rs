//! `@ignore-nullable-return`: a declaration that admits `null` and says it is not to be reported.
//!
//! The stub set writes it over every iterator's `current()` and `key()` and over
//! `Closure::bind()`, where PHPStan's own types leave the `null` out or make the union benevolent.
//! Read as the return without the `null`, in the docblock and in the native hint alike -- for a
//! declaration with no code, which is what a stub is. A body keeps the `null` its returns are
//! checked against, and so do its callers.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_null_the_declaration_excuses_is_not_reported_and_one_it_does_not_is() {
    check(
        r#"
//- /src/Cursor.php
<?php
namespace App;

final class Row
{
    public function id(): int { return 1; }
}

abstract class Cursor
{
    /**
     * @return Row|null
     * @ignore-nullable-return
     */
    public function current() {}

    /** @psalm-ignore-nullable-return */
    abstract public function first(): ?Row;

    /** @ignore-nullable-return */
    public function written(): ?Row { return null; }

    /** @return Row|null */
    public function last() { return null; }
}

function read(Cursor $rows): int
{
    return $rows->current()->id() + $rows->first()->id() + $rows->last()->id()
        + $rows->written()->id();
}
"#,
        expect![[r#"
            29:60-29:73 warning [possibly-null-receiver] Cannot call method id() on ?App\Row
            30:11-30:27 warning [possibly-null-receiver] Cannot call method id() on ?App\Row
        "#]],
    );
}
