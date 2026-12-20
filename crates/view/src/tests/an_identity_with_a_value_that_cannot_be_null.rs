//! `$a === $b` that held makes them one value, so whatever sentinel `$b` cannot hold, `$a` does not.
//!
//! A variable, a property, an element and a call are each a value the declarations settle, the way a
//! class constant is. `if ($node->parent === $found)` with a `Folder $found` leaves the parent a
//! `Folder`-compatible non-null; `$found` declared `?Folder` proves nothing, and neither does the
//! side where the identity failed.
//!
//! The other side is read where the identity is written: in `$found && $found === $node->parent`
//! the `$found &&` has already ruled its null out, and reading it at the start of the condition
//! would not know.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn an_identity_with_a_value_that_cannot_be_null_rules_null_out() {
    check_view(
        r#"
//- /src/Folder.php
<?php
namespace App;

class Folder
{
    public ?Folder $parent = null;

    public function lookup(): ?Folder { return null; }
}

//- /src/Walker.php
<?php
namespace App;

final class Walker
{
    public function walk(Folder $node, Folder $found, ?Folder $maybe): void
    {
        $plain = $node->parent;
        if ($plain === $found) {
            $p@plain@lain;
        }
        $nullable = $node->parent;
        if ($nullable === $maybe) {
            $n@nullable@ullable;
        }
        $failed = $node->parent;
        if ($failed !== $found) {
            $f@failed@ailed;
        }
        $looked = $node->lookup();
        $guarded = $node->parent;
        if ($looked && $guarded === $looked) {
            $g@guarded@uarded;
        }
        $called = $node->parent;
        if ($called === $node->lookup()) {
            $c@called@alled;
        }
    }
}
"#,
        &[
            Query::variable_type("against a value that cannot be null", "plain"),
            Query::variable_type("against a nullable value", "nullable"),
            Query::variable_type("the failing side", "failed"),
            Query::variable_type("against a value an operand before it proved", "guarded"),
            Query::variable_type("against a call that may return null", "called"),
        ],
        expect![[r#"
            against a value that cannot be null
            - Folder
            against a nullable value
            - ?Folder
            the failing side
            - ?Folder
            against a value an operand before it proved
            - Folder
            against a call that may return null
            - ?Folder
        "#]],
    );
}
