//! A list whose element is a union read off a declaration -- interned, in another file -- is
//! `array<A|B>`, not `A|B[]`: PHP reads the second as `A|(B[])`, a different type and one the
//! value is not.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_spread_of_a_declared_union_element() {
    check_view(
        &[r#"
//- /src/Nodes.php
<?php
namespace App;

class Element {}
class Attribute {}

class Nodes
{
    /** @return array<int, Element|Attribute> */
    public function all(): array { return []; }
}

//- /src/Reader.php
<?php
namespace App;

class Reader
{
    public function read(Nodes $nodes): void
    {
        $k@kept@ept = [...$nodes->all()];
    }
}
"#]
        .concat(),
        &[Query::variable_type(
            "spread from another file's declaration",
            "kept",
        )],
        expect![[r#"
            spread from another file's declaration
            - array<Element|Attribute>
        "#]],
    );
}
