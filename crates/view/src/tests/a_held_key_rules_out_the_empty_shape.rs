//! `isset($row['age'])` holding, about `$row` itself: of `array{}|array{name: string, age?: int}`
//! the empty arm is gone, because it is the one arm that holds none of what the declaration lists.
//!
//! The rule for when the empty arm speaks is the one `possibly-absent-key` reports a read under,
//! so a guard on one key silences the reads of the others it settles -- `if (!isset($m[1]))
//! continue;` above `$m[0]` is how a caller of `preg_match` writes it.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_key_found_leaves_the_arms_that_may_hold_it() {
    check_view(
        &[r#"
//- /src/Profile.php
<?php
namespace App;

class Profile
{
    /** @param array{}|array{name: string, age?: int} $row */
    public function tested(array $row): void
    {
        if (isset($row['age'])) {
            $r@isset@ow;
        }
    }

    /** @param array{}|array{0: string, 1?: string}|null $m */
    public function bails(?array $m): void
    {
        if (!isset($m[1])) {
            return;
        }
        $m@bails@;
    }

    /** @param array{}|array{name: string} $row */
    public function filled(array $row): void
    {
        if (!empty($row['name'])) {
            $r@not_empty@ow;
        }
    }

    /** @param array{}|array{name: string} $row */
    public function unlisted(array $row): void
    {
        if (isset($row['other'])) {
            $r@unlisted@ow;
        }
    }

    /** @param array{}|array{name: string} $row */
    public function absent(array $row): void
    {
        if (isset($row['name'])) {
            return;
        }
        $r@absent@ow;
    }
}
"#]
        .concat(),
        &[
            Query::variable_type("an optional key found", "isset"),
            Query::variable_type(
                "past a branch that leaves without it, and not null",
                "bails",
            ),
            Query::variable_type("`!empty` finds it too", "not_empty"),
            Query::variable_type(
                "a key no arm lists says nothing about the empty one",
                "unlisted",
            ),
            Query::variable_type("not finding it proves nothing", "absent"),
        ],
        expect![[r#"
            an optional key found
            - array{name: string, age?: int}
            past a branch that leaves without it, and not null
            - array{0: string, 1?: string}
            `!empty` finds it too
            - array{name: string}
            a key no arm lists says nothing about the empty one
            - array{}|array{name: string}
            not finding it proves nothing
            - array{}|array{name: string}
        "#]],
    );
}
