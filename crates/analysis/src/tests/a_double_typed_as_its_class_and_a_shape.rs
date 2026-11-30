//! A test double typed as the class it extends and the properties it adds.
//!
//! `@var Transaction&object{commits: int, rollbacks: int}` on a `Transaction` property: the class is
//! what the code under test is handed, the shape is what the test reads back. Reported as two
//! undefined properties on a real project's test, because the docblock lost to the hint and the
//! shape was read only where no class was named.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn the_counters_a_shape_adds_to_a_class_are_defined() {
    check(
        r#"
//- /src/Transaction.php
<?php
namespace Db;
class Transaction {
    public function commitOrRelease(): void {}
}

//- /tests/ReleaserTest.php
<?php
namespace Tests;

use Db\Transaction;

final class ReleaserTest {
    /**
     * @var \Db\Transaction&object{commits: int, rollbacks: int}
     */
    private Transaction $transaction;

    public function setUp(): void {
        $this->transaction = new class extends Transaction {
            public int $commits = 0;
            public int $rollbacks = 0;
            public function commitOrRelease(): void { $this->commits++; }
        };
    }

    public function testCommits(): int {
        $this->transaction->commitOrRelease();
        return $this->transaction->commits + $this->transaction->rollbacks
            + $this->transaction->retries;
    }
}
"#,
        expect![[r#"
            23:35-23:42 error [undefined-property] Undefined property Db\Transaction::$retries
        "#]],
    );
}
