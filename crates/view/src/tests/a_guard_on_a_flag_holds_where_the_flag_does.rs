//! `if ($signedIn && $account === null) { return; }`, and below it `$signedIn` tested again: there
//! the account is there, because the guard left only on the path where it was not.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn the_flag_tested_again_settles_what_the_guard_left() {
    check_view(
        &[r#"
//- /src/Session.php
<?php
namespace App;

class Account {}

class Session
{
    public function find(): ?Account { return null; }

    public function again(bool $signedIn): void
    {
        $account = $this->find();
        if ($signedIn && $account === null) {
            return;
        }
        if ($signedIn && $acc@operand@ount) {
        }
    }

    public function branch(bool $signedIn): void
    {
        $account = $this->find();
        if ($signedIn && $account === null) {
            return;
        }
        if (!$signedIn) {
            return;
        } else {
            $acc@else@ount;
        }
    }

    public function rewritten(bool $signedIn): void
    {
        $account = $this->find();
        if ($signedIn && $account === null) {
            return;
        }
        $signedIn = true;
        if ($signedIn) {
            $acc@rewritten@ount;
        }
    }

    public function other_way(bool $signedIn): void
    {
        $account = $this->find();
        if (!$signedIn && $account === null) {
            return;
        }
        if ($signedIn) {
            $acc@other_way@ount;
        }
    }

    public function stays(bool $signedIn): void
    {
        $account = $this->find();
        if ($signedIn && $account === null) {
            $signedIn = false;
        }
        if ($signedIn) {
            $acc@stays@ount;
        }
    }
}
"#]
        .concat(),
        &[
            Query::variable_type("tested again on the left of `&&`", "operand"),
            Query::variable_type("the else of a test that it is false", "else"),
            Query::variable_type("the flag written between", "rewritten"),
            Query::variable_type("tested for the other truth", "other_way"),
            Query::variable_type("a branch that does not leave", "stays"),
        ],
        expect![[r#"
            tested again on the left of `&&`
            - Account
            the else of a test that it is false
            - Account
            the flag written between
            - ?Account
            tested for the other truth
            - ?Account
            a branch that does not leave
            - ?Account
        "#]],
    );
}
