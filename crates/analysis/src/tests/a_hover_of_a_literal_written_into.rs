//! A hover on a literal something wrote a key into says what the checks see.
//!
//! The card reads the binding itself, to say how the name was bound, and it had its own copy of
//! resolving that binding -- without the half that folds in the writes made since. So a literal
//! given a key in a branch hovered as the literal it started as, everywhere below the write, while
//! every check and every `$copy = $orders` saw both keys.

use expect_test::expect;

use crate::tests::{Query, check};

#[test]
fn the_card_counts_the_writes_since_the_literal() {
    check(
        r#"
//- /src/app.php
<?php
function summary(bool $withRefunds): int
{
    $orders = ['open' => 3];
    if ($withRefunds) {
        $orders['refunded'] = 'none';
    }
    foreach ($ord@loop@ers as $count) {
    }
    return count($ord@count@ers);
}
"#,
        &[
            Query::hover("the loop's subject", "loop"),
            Query::hover("an argument", "count"),
        ],
        expect![[r#"
            the loop's subject
            - code: array{open: int, refunded: non-falsy-string} $orders
            - note: assigned
            an argument
            - code: array{open: int, refunded: non-falsy-string} $orders
            - note: assigned
        "#]],
    );
}
