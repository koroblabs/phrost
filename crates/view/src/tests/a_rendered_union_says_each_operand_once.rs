//! A union printed in a hover or a message names each operand once, even where one operand arrived
//! as a union of its own with brackets in it.
//!
//! The renderer opens an operand that is itself a pipe list so a repeat can be folded, and it used
//! to refuse any text holding a bracket -- so the elements of `string[]|array<string|array<int,
//! int>>` printed `string|string|array<int, int>`, which a diagnostic then quoted. Only the `|`s
//! outside every bracket are operand separators.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn an_element_union_with_brackets_names_each_operand_once() {
    check_view(
        r#"
//- /src/Pool.php
<?php
namespace App;

final class Pool
{
    /** @param string[]|array<string|array<int, int>> $servers */
    public function add(array $servers): void
    {
        foreach ($servers as $server) {
            $s@server@erver;
        }
    }
}
"#,
        &[Query::variable_type("each server", "server")],
        expect![[r#"
            each server
            - string|array<int, int>
        "#]],
    );
}
