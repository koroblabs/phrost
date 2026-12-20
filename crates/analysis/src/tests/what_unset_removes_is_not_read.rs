//! What `unset(...)` removes is not read, so a null on the way to it is not reported.
//!
//! PHP 8.5 says nothing for an element unset from a null, from a null element, from a property of
//! a null object, or for an undeclared property unset outright -- run with every warning on. A
//! call inside the target is still evaluated, and so is a plain read beside it.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_null_on_the_way_to_what_unset_removes_is_not_reported() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

class Entry
{
    public array $tags = [];
    public ?Entry $parent = null;
}

final class Ledger
{
    private ?array $byKey = null;

    public function lookup(string $key): ?Entry { return null; }

    public function forget(string $key): void
    {
        unset($this->byKey[$key]);
        $entry = $this->lookup($key);
        unset($entry->tags[$key], $entry->parent->tags[$key]);
        unset($this->scratch);
        unset($this->lookup($key)->tags[$key]);
        echo $this->byKey[$key];
    }
}
"#,
        expect![[r#"
            23:14-23:26 warning [possibly-null-subscript] Cannot read an element of ?array
        "#]],
    );
}
