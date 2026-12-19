//! A parameter's docblock naming subclasses of its hint's class is what the body reads, and so is
//! a free function's `@return` naming one.
//!
//! A method's return already read it -- a stored declaration chose with the hierarchy in hand -- and
//! a parameter inside the body did not, because the body layer picks between a hint and a docblock
//! with no hierarchy and the hint won. `@param Identifier|Expr` over `Node $name` read as `Node`,
//! and so did `@param Identifier`. The body now keeps the question for the view; a docblock naming a
//! class with no relation to the hint still loses, and a `null` the hint does not admit with it.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_docblock_naming_subclasses_of_the_hint_is_read_in_the_body() {
    check_view(
        r#"
//- /src/a.php
<?php
interface Node {}
class Identifier implements Node {}
class Expr implements Node {}
class Other {}
/**
 * @param Identifier|Expr $several
 * @param Identifier $one
 * @param Other $unrelated
 * @param Identifier|null $addsNull
 * @param Identifier|null $keepsNull
 * @param ?Identifier $shortNull
 * @param Node $restated
 * @return Identifier|Expr
 */
function f(Node $several, Node $one, Node $unrelated, Node $addsNull, ?Node $keepsNull, Node $shortNull, Node $restated): Node {
    $a@several@ = $several;
    $b@one@ = $one;
    $c@unrelated@ = $unrelated;
    $d@adds_null@ = $addsNull;
    $e@keeps_null@ = $keepsNull;
    $h@short_null@ = $shortNull;
    $i@restated@ = $restated;
    return $several;
}
class K {
    /** @param Identifier $node */
    public function m(Node $node): void {
        $g@method@ = $node;
    }
}
class L extends K {
    public function m($node): void {
        $j@inherited@ = $node;
    }
}
/** @return Identifier|null */
function nullable(): Node {}
function g(): void {
    $r@returned@ = f(new Identifier(), new Identifier(), new Identifier(), new Identifier(), null, new Identifier(), new Identifier());
    $s@returned_null@ = nullable();
}
"#,
        &[
            Query::variable_type("several subclasses", "several"),
            Query::variable_type("one subclass", "one"),
            Query::variable_type("an unrelated class", "unrelated"),
            Query::variable_type("a null the hint refuses", "adds_null"),
            Query::variable_type("a null the hint admits", "keeps_null"),
            Query::variable_type("a short null the hint refuses", "short_null"),
            Query::variable_type("the hint restated", "restated"),
            Query::variable_type("a method's parameter", "method"),
            Query::variable_type("an untyped override's parameter", "inherited"),
            Query::variable_type("a free function's return", "returned"),
            Query::variable_type("a return adding a null the hint refuses", "returned_null"),
        ],
        expect![[r#"
            several subclasses
            - Identifier|Expr
            one subclass
            - Identifier
            an unrelated class
            - Node
            a null the hint refuses
            - Node
            a null the hint admits
            - ?Identifier
            a short null the hint refuses
            - Node
            the hint restated
            - Node
            a method's parameter
            - Identifier
            an untyped override's parameter
            - Identifier
            a free function's return
            - Identifier|Expr
            a return adding a null the hint refuses
            - Node
        "#]],
    );
}
