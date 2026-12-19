//! An element written in a branch says nothing about a declared parameter on the path that skipped
//! it.
//!
//! PHP creates an array when an element is written to a name that held nothing, so an element write
//! settles that the name holds an array -- for an untyped parameter it is the only thing that says
//! so. A declared one that admits other things keeps its declaration where the write may not have
//! run: Symfony's `EventDispatcher` writes `$listener[0]` behind `is_array($listener)`, and read as
//! an `array` from there on, its `$listener instanceof \Closure` was always false.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn an_element_written_in_a_branch_leaves_the_declaration() {
    check_view(
        r#"
//- /src/a.php
<?php
function guarded(callable|array $listener): void {
    if (\is_array($listener) && isset($listener[0])) {
        $listener[0] = 1;
    }
    $a@guarded@ = $listener;
}
function always(?array $options = null): void {
    $options['x'] = 1;
    $b@always@ = $options;
}
function untyped($form, bool $c): void {
    if ($c) {
        $form['x'] = 1;
    }
    $d@untyped@ = $form;
}
"#,
        &[
            Query::variable_type("written in a branch", "guarded"),
            Query::variable_type("written on every path", "always"),
            Query::variable_type("an untyped parameter", "untyped"),
        ],
        expect![[r#"
            written in a branch
            - callable|array
            written on every path
            - array
            an untyped parameter
            - array
        "#]],
    );
}
