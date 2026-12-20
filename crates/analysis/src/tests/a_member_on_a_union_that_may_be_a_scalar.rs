//! `possibly-non-object-receiver`: a member reached through a union that may be a scalar as well as
//! the class the access resolved on.
//!
//! The null and false halves have checks of their own and are not named here; an `int` or a
//! `string` beside the class is the same fatal on a method call.

use expect_test::expect;

use super::diagnostics::check_asked_for;

#[test]
fn a_scalar_beside_the_class_is_reported_where_asked_for() {
    check_asked_for(
        r#"
//- /src/Stamp.php
<?php
namespace App;

final class Stamp
{
    public function year(): int { return 0; }
    public ?int $day = null;
}

/** @return Stamp|false */
function parse(string $s) { return false; }

/** @return int|false */
function seconds(string $s) { return 0; }

/** @param Stamp|int|string $either */
function read(Stamp|int|string $either, ?Stamp $maybe, string $s): int
{
    $stamp = parse($s) ?: seconds($s);
    if (!$stamp) {
        return 0;
    }
    $total = $stamp->year();
    $total += $either->year();
    $total += $maybe?->year() ?? 0;
    $total += isset($either->day) ? 1 : 0;
    if ($either instanceof Stamp) {
        $total += $either->year();
    }
    return $total;
}
"#,
        &["possibly-non-object-receiver"],
        expect![[r#"
            23:22-23:26 warning [possibly-non-object-receiver] Cannot call method year() on int, which this may be
            24:24-24:28 warning [possibly-non-object-receiver] Cannot call method year() on int, which this may be
        "#]],
    );
}
