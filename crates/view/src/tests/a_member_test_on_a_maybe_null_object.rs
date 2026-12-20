//! `method_exists($x, 'm')` and `property_exists($x, 'p')` holding prove `$x` is not null.
//!
//! PHP refuses anything but an object or a string as the first argument -- null, `false`, an int, a
//! float, an array and a resource are each a `TypeError` -- and `''` names no class, so the test
//! answers `false` for it. Where the test held, what is left of a `?Page` is the `Page`.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_member_test_that_held_rules_null_out() {
    check_view(
        r#"
//- /src/Page.php
<?php
namespace App;

class Page
{
    public array $children = [];
}

//- /src/Tree.php
<?php
namespace App;

final class Tree
{
    public function find(): ?Page { return null; }

    public function walk(): void
    {
        $method = $this->find();
        if (method_exists($method, 'children')) {
            $m@method@ethod;
        }
        $property = $this->find();
        if (property_exists($property, 'children')) {
            $p@property@roperty;
        }
        $failed = $this->find();
        if (!method_exists($failed, 'children')) {
            $f@failed@ailed;
        }
    }
}
"#,
        &[
            Query::variable_type("method_exists held", "method"),
            Query::variable_type("property_exists held", "property"),
            Query::variable_type("the failing side", "failed"),
        ],
        expect![[r#"
            method_exists held
            - Page
            property_exists held
            - Page
            the failing side
            - ?Page
        "#]],
    );
}
