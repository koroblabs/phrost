//! What `($a ?? $b)->na|` offers: the members of what the choice may be.
//!
//! The text scanner refuses a choice in parentheses on purpose -- it reads one chain, and `??`,
//! `?:` and a ternary are two values. Refused, the list was empty while goto and the diagnostics,
//! reading the same access off the tree, answered. Once a letter of the name is written the tree
//! has the access, and its receiver is resolved the way theirs is.

use expect_test::expect;

use crate::tests::{Query, check};

#[test]
fn a_coalesce_in_parentheses_offers_the_members_of_what_it_may_be() {
    check(
        r#"
//- /src/Cover.php
<?php
namespace App;

final class Shelf
{
    public function coverUrl(): string { return ''; }
    public function coverWidth(): int { return 0; }
}

function show(?Shelf $model): string
{
    return ($model ?? null)?->cov@here@;
}
"#,
        &[Query::completion("after the nullsafe operator", "here")],
        expect![[r#"
            after the nullsafe operator
            - coverUrl [method]  : string  writes `()`
            - coverWidth [method]  : int  writes `()`
            - ... and the client must ask again
            - accepting the first leaves `return ($model ?? null)?->coverUrl;`
        "#]],
    );
}
