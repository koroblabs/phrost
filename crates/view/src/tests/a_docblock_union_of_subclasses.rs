//! A docblock naming several subclasses of a native hint's class is read over the hint.
//!
//! The rule was asked of the one class a union reduces to, and `Identifier|Expr` -- two classes
//! that each implement `Node` and share no parent -- reduces to none, so the hint won. php-parser
//! declares the name of every call node that way.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_docblock_naming_several_subclasses_is_read_over_the_hint() {
    check_view(
        r#"
//- /src/a.php
<?php
interface Node {}
class Identifier implements Node {}
class Expr implements Node {}
class Other {}
class Call {
    /** @var Identifier|Expr */
    public Node $name;
    /** @var Identifier|Other */
    public Node $unrelated;
    /** @var Identifier|Expr|null */
    public ?Node $maybe;
    /** @var null */
    public ?Node $nothing;
}
function read(Call $call): void {
    $a@subclasses@ = $call->name;
    $b@unrelated@ = $call->unrelated;
    $c@nullable@ = $call->maybe;
    $d@null@ = $call->nothing;
}
"#,
        &[
            Query::variable_type("each a subclass", "subclasses"),
            Query::variable_type("one unrelated", "unrelated"),
            Query::variable_type("with null", "nullable"),
            Query::variable_type("only null", "null"),
        ],
        expect![[r#"
            each a subclass
            - Identifier|Expr
            one unrelated
            - Node
            with null
            - Identifier|Expr|null
            only null
            - ?Node
        "#]],
    );
}
