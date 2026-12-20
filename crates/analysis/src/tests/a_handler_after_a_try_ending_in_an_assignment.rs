//! What a `catch` sees of a name the `try` body last assigned.
//!
//! A handler runs after a throw somewhere in the body, so a write there reaches it only if something
//! after the write could have thrown. An assignment that is the body's last statement has nothing
//! after it, and if its own right side threw, the name was never written -- so the handler holds what
//! the name held before. Read the other way, every `try { $x = $x->next(); } catch (...) {
//! $x->undo(); }` judged `undo()` against what `next()` might have returned.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_handler_holds_what_the_name_held_before_the_last_assignment() {
    check(
        r#"
//- /stubs.php
<?php
class Exception {}

//- /src/Ledger.php
<?php
namespace App;

final class Entry
{
    public function settle(): ?self { return $this; }
    public function revert(): void {}
}

final class Ledger
{
    public function last(Entry $entry): void
    {
        try {
            $entry = $entry->settle();
        } catch (\Exception $e) {
            $entry->revert();
        }
    }

    public function notLast(Entry $entry): void
    {
        try {
            $entry = $entry->settle();
            $this->audit();
        } catch (\Exception $e) {
            $entry->revert();
        }
    }

    public function past(Entry $entry): void
    {
        try {
            $entry = $entry->settle();
        } catch (\Exception $e) {
            return;
        }
        $entry->revert();
    }

    private function audit(): void {}
}
"#,
        expect![[r#"
            27:13-27:19 warning [possibly-null-receiver] Cannot call method revert() on ?App\Entry
            38:9-38:15 warning [possibly-null-receiver] Cannot call method revert() on ?App\Entry
        "#]],
    );
}
