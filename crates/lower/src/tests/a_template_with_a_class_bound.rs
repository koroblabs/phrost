//! A parameter or return that is a method's own template, bounded by a class, lowers as the bound.
//!
//! `@template THull of Hull` + `@param THull $hull` hands the body at least a `Hull` whatever the
//! call, and `@return THull` returns at least one where the contract cannot settle which. PHPStan
//! reads both that way. A bound that is not made only of classes -- `K of array-key` -- is wider than
//! every real value and stays refused, as does a template with no bound. The dump shows a return's
//! docblock type and not a parameter's, so the parameter half is pinned where it is read:
//! `phrost-view`'s `a_parameter_of_a_bounded_template`.

use expect_test::expect;

use super::check_hir;

#[test]
fn a_template_with_a_class_bound_lowers_as_the_bound() {
    check_hir(
        r#"
//- /src/app.php
<?php

/**
 * @template THull of Hull
 * @param  THull  $hull
 * @param  ?THull  $spare
 * @return THull|null
 */
function refit($hull, $spare) {}

/**
 * @template K of array-key
 * @param  K  $key
 * @return K
 */
function key_of($key) {}

/**
 * @template T
 * @param  T  $any
 * @return T
 */
function anything($any) {}
"#,
        expect![[r#"
            function refit($hull, $spare) doc: ?Hull @ 9:10-9:15  [doc]
            function key_of($key) @ 16:10-16:16  [doc]
            function anything($any) @ 23:10-23:18  [doc]
        "#]],
    );
}
