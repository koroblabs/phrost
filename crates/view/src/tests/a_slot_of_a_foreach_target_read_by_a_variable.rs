//! A slot of a `foreach` target, read with a key that is not written out.
//!
//! Such a read takes the last write into *any* slot, which is the answer only for an array built
//! here: a `foreach` target arrives holding what the iterated value held, as a parameter does.
//! `foreach (['delta'] as $key) { $value[$key] = (int) ...; }` then `foreach (['other'] as $key) {
//! $value[$key] }` read the `'other'` the caller sent as the `int` written into `'delta'`. A written
//! key still finds its own write.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_computed_key_does_not_read_another_slots_write_on_a_foreach_target() {
    check_view(
        r#"
//- /src/a.php
<?php
class Pen {}

function run(array $values): void
{
    foreach ($values as $value) {
        if (!is_array($value)) {
            continue;
        }
        foreach (['delta'] as $key) {
            $value[$key] = 1;
        }
        foreach (['other'] as $key) {
            $ra@computed@w = $value[$key];
        }
        $value['pen'] = new Pen();
        $pe@written@n = $value['pen'];
    }
}
"#,
        &[
            Query::variable_type("read by a computed key", "computed"),
            Query::variable_type("read by the key it was written under", "written"),
        ],
        expect![[r#"
            read by a computed key
            - (no type)
            read by the key it was written under
            - Pen
        "#]],
    );
}
