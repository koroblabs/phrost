//! `$same = $a === $b->c; if ($a && $same)`: the identity's other side is read where the flag is
//! tested, so the `$a &&` beside it decides what `$b->c` cannot be.
//!
//! Only while `$a` still holds the value it was compared as -- a write to it between the flag and
//! the test makes the flag about a value nothing tests any more.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_flag_holding_an_identity_reads_its_other_side_where_it_is_tested() {
    check_view(
        r#"
//- /src/Leaf.php
<?php
namespace App;

class Leaf
{
    public ?Leaf $holder = null;
}

//- /src/Sorter.php
<?php
namespace App;

final class Sorter
{
    public function nearest(Leaf $leaf): ?Leaf { return null; }

    public function sort(Leaf $leaf): void
    {
        $box = $this->nearest($leaf);
        $inside = $box === $leaf->holder;
        if ($box && $inside) {
            $kept = $leaf->holder;
            $k@kept@ept;
        }
        $other = $this->nearest($leaf);
        $within = $other === $leaf->holder;
        $other = $this->nearest($leaf);
        if ($other && $within) {
            $moved = $leaf->holder;
            $m@moved@oved;
        }
        $alone = $this->nearest($leaf);
        $match = $alone === $leaf->holder;
        if ($match) {
            $bare = $leaf->holder;
            $b@bare@are;
        }
    }
}
"#,
        &[
            Query::variable_type("tested beside the flag", "kept"),
            Query::variable_type("rewritten between", "moved"),
            Query::variable_type("nothing tested it", "bare"),
        ],
        expect![[r#"
            tested beside the flag
            - Leaf
            rewritten between
            - ?Leaf
            nothing tested it
            - ?Leaf
        "#]],
    );
}
