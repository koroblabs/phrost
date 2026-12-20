//! A truthiness test over `$order->lines ?? []` proves `$order` is not null.
//!
//! The coalesce hands back its right operand when the left is absent, and a falsy right operand
//! cannot pass a truthiness test -- so where `if ($order->lines ?? [])` holds, the value came from the
//! left, and the object it was read off was there. Templates count that way: `@if($page->tags ??
//! [])` and then `count($page->tags)`, where the page may be null.
//!
//! Only where the guard rules the fallback out: `is_array($order->lines ?? [])` holds of the `[]`,
//! and a truthy fallback like `'none'` can be the value that passed.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_truthy_coalesce_over_a_falsy_default_proves_the_receiver() {
    check_view(
        r#"
//- /src/Order.php
<?php
namespace App;

final class Order
{
    public ?array $lines = null;
    public ?string $note = null;
}

//- /src/Summary.php
<?php
namespace App;

final class Summary
{
    public function find(): ?Order { return null; }

    public function render(): void
    {
        $empty = $this->find();
        if ($empty->lines ?? []) {
            $e@empty@mpty;
        }
        $blank = $this->find();
        if ($blank->note ?? '') {
            $b@blank@lank;
        }
        $zero = $this->find();
        if ($zero->lines ?? 0) {
            $z@zero@ero;
        }
        $off = $this->find();
        if (($off->note ?? FALSE) !== FALSE) {
            $o@off@ff;
        }
        $kind = $this->find();
        if (is_array($kind->lines ?? [])) {
            $k@kind@ind;
        }
        $truthy = $this->find();
        if ($truthy->note ?? 'none') {
            $t@truthy@ruthy;
        }
        $failed = $this->find();
        if (!($failed->lines ?? [])) {
            $f@failed@ailed;
        }
    }
}
"#,
        &[
            Query::variable_type("over an empty array", "empty"),
            Query::variable_type("over an empty string", "blank"),
            Query::variable_type("over zero", "zero"),
            Query::variable_type("not identical to a false default", "off"),
            Query::variable_type("a kind test the default passes", "kind"),
            Query::variable_type("a truthy default", "truthy"),
            Query::variable_type("the failing side", "failed"),
        ],
        expect![[r#"
            over an empty array
            - Order
            over an empty string
            - Order
            over zero
            - Order
            not identical to a false default
            - Order
            a kind test the default passes
            - ?Order
            a truthy default
            - ?Order
            the failing side
            - ?Order
        "#]],
    );
}
