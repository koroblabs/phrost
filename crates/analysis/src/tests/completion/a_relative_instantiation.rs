//! What `(new static())->`, `(new self())->` and `(new parent())->` offer.
//!
//! The scanner kept the name after `new` as a written class, and a class called `static` is one no
//! project declares -- so the list was empty while goto on the same name went to the method. The
//! three are read the way `static::`, `self::` and `parent::` are, which also makes the private
//! members of the class the code runs in reachable, as PHP lets them be.

use expect_test::expect;

use crate::tests::{Query, check};

#[test]
fn a_relative_instantiation_offers_the_members_of_the_class_it_names() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

class Ledger
{
    public function settle(): static { return $this; }
    private function seal(): void {}

    public static function open(): static
    {
        return (new static())->se@here@;
    }
}
"#,
        &[Query::completion(
            "after a parenthesised new static",
            "here",
        )],
        expect![[r#"
            after a parenthesised new static
            - seal [method]  : void  writes `()`
            - settle [method]  : static  writes `()`
            - ... and the client must ask again
            - accepting the first leaves `return (new static())->seal;`
        "#]],
    );
}
