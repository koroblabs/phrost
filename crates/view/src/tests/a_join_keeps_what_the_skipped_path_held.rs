//! Three ways a join of a conditional write lost the value on the path that skipped it.
//!
//! Each made the written value look like the whole answer, which is the form `CLAUDE.md` names: a
//! reduction that makes an answer look more specific hides every rule behind it. All three were
//! found through `impossible-instanceof`, which reported an `instanceof` the lost operand could
//! pass as always false.
//!
//! - A union beside its parent class: `B|O` and `T` "named one class", because a union's class is
//!   the parent its operands share -- so the join kept the write.
//! - An assignment in the condition: the skipped path was read where the construct begins, before
//!   the condition ran, and found the name bound by nothing.
//! - A nullable union inside a union: an interned `?(A|B)` hides its union under the null's
//!   wrapper, and a guard on the join left that operand whole.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_join_keeps_what_the_skipped_path_held() {
    check_view(
        r#"
//- /src/a.php
<?php
abstract class T {}
final class B extends T {}
final class O extends T {}
final class G extends T { public function w(): B|O { return new B(); } }
function known(): B|int { return 1; }
function union_beside_its_parent(T $t): void {
    if ($t instanceof G) {
        $t = $t->w();
    }
    $a@parent@ = $t;
}
function assigned_in_the_condition(): void {
    if (1 === $r = known()) {
        $r = null;
    }
    $b@condition@ = $r;
}
final class M {
    private B|string|null $node = null;
    public function nullable_union_inside(B|string|null $n = null): void {
        if (\is_string($n ??= $this->node)) {
            $n = new B();
        }
        $c@nullable@ = $n;
    }
}
"#,
        &[
            Query::variable_type("a union beside its parent class", "parent"),
            Query::variable_type("an assignment in the condition", "condition"),
            Query::variable_type("a nullable union inside a union", "nullable"),
        ],
        expect![[r#"
            a union beside its parent class
            - B|O|T
            an assignment in the condition
            - B|int|null
            a nullable union inside a union
            - B|null
        "#]],
    );
}
