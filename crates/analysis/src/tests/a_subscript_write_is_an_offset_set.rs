//! `$object[$key] = $value` on an `ArrayAccess` is the `offsetSet($key, $value)` call PHP makes of
//! it, so what is written is judged against what that method takes -- with the receiver's own type
//! arguments in place of the class's templates, including arguments written in this very file.
//!
//! An array receiver has no such method and is a different question; an append names no key and is
//! left alone rather than paired with the wrong parameter.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_subscript_write_is_judged_against_offset_set() {
    check(
        r#"
//- /src/stubs.php
<?php
interface ArrayAccess {}

//- /src/app.php
<?php
declare(strict_types=1);

namespace App;

/**
 * @template K of object
 * @template V
 */
final class Registry implements \ArrayAccess
{
    /**
     * @param K $key
     * @param V $value
     */
    public function offsetSet($key, mixed $value): void {}
}

final class Row {}

/** @param Registry<Row, int> $counts */
function count_rows(Registry $counts, Row $row, string $label, array $plain): void
{
    $counts[$row] = 1;
    $counts[$row] = $label;
    $counts->offsetSet($row, $label);
    $counts[] = $label;
    $plain['x'] = $label;
}
"#,
        expect![[r#"
            25:21-25:27 error [incompatible-argument] $value takes int, and this is string
            26:30-26:36 error [incompatible-argument] $value takes int, and this is string
        "#]],
    );
}
