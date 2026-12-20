//! A returned value that may be null and is refused by the declaration when it is not.
//!
//! `?Img` out of a function declared `string` fails on every run, not only on the one that gets
//! nothing, so the report is the incompatible one -- and only one report per return. A union with
//! one branch the declaration takes, and an object PHP converts to the string declared, stay the
//! null check's business.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_maybe_null_object_the_declaration_refuses_is_reported_as_incompatible() {
    check(
        r#"
//- /src/app.php
<?php
final class Img { public static function load(): ?static { return null; } }
final class Label { public function __toString(): string { return ''; } }

final class Probe
{
    public function label(): ?Label { return null; }

    public function image(): string
    {
        return Img::load();
    }

    public function named(): string
    {
        return $this->label();
    }

    public function either(bool $b): string
    {
        $v = $b ? Img::load() : 'x';
        return $v;
    }
}
"#,
        expect![[r#"
            11:16-11:27 error [incompatible-return] Cannot return ?Img where string is declared
            16:16-16:30 warning [possibly-null-return] ?Label returned where string is declared
            22:16-22:18 warning [possibly-null-return] Img|non-falsy-string|null returned where string is declared
        "#]],
    );
}
