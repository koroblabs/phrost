//! A key read from a shape that may be null is the field, whichever spelling the shape arrived in.
//! The written one -- a docblock in this file -- and a built `?T` both looked through the null; the
//! interned one -- the same docblock in another file -- answered nothing, so every field of a
//! method declared `?array{...}` was untyped wherever it was called from.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn the_field_is_read_through_the_null() {
    check_view(
        r#"
//- /src/Vehicle.php
<?php
class Scan {}
class Vehicle
{
    /** @return ?array{plate: string, scan: Scan|null} */
    public function registration(): ?array { return null; }
}

//- /src/view.php
<?php
function show(Vehicle $car): void
{
    $info = $car->registration();
    $plate = $info['plate'];
    $rows = ['reg' => $car->registration()];
    $scan = $rows['reg']['scan'] ?? null;
    $plate@plate@;
    $scan@scan@;
}
"#,
        &[
            Query::variable_type("a field of a nullable shape", "plate"),
            Query::variable_type("a field one level further in", "scan"),
        ],
        expect![[r#"
            a field of a nullable shape
            - string
            a field one level further in
            - ?Scan
        "#]],
    );
}
