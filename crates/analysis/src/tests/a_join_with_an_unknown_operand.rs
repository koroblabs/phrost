//! A conditional write joined with a value nothing describes is not the written value alone.
//!
//! The name held *something* before the branch, so the join has an operand of unknown type; leaving
//! it out made the written one look like the whole answer, and every check took it at its word.
//! A name nothing bound before the branch is different -- there is no value on the skipped path --
//! and keeps what it always had.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn an_unknown_operand_keeps_a_join_from_claiming_every_run() {
    check(
        r#"
//- /src/app.php
<?php
namespace App;

final class A { public function a(): void {} }
final class B { public function b(): void {} }

function takesB(B $b): void {}

function joined($make, bool $c): void
{
    $r = $make();
    if ($c) {
        $r = new A();
    }
    $r->b();
    takesB($r);

    $x = $make();
    if ($c) {
        $x = null;
    }
    $x->a();

    if ($c) {
        $y = new A();
    }
    $y->b();
}
"#,
        expect![[r#"
            27:9-27:10 error [undefined-method] Undefined method App\A::b()
        "#]],
    );
}
