//! Which by-reference parameters a body only writes into -- see `reference_writes.rs`.
//!
//! One function per spelling, and every one that replaces the value has to stay unmarked: a mark
//! withholds `incompatible-reference`, so a spelling read wrongly here is a finding lost there.

use expect_test::expect;

use super::check_hir;

#[test]
fn every_spelling_of_a_write_and_of_a_write_into() {
    check_hir(
        r#"
//- /src/f.php
<?php
function appends(&$a) { if (!is_array($a)) {} $a[] = 1; $a['k'] = 2; }
function member(&$a) { $a->items[] = 1; $a?->touch(); }
function captured(&$a) { return function () use ($x, &$a) { $a[] = 1; }; }
function compared(&$a) { return $a === [] || $a == null; }
function unnamed(&$a) {}
function assigned(&$a) { $a = []; }
function compound(&$a) { $a .= 'x'; }
function coalesced(&$a) { $a ??= []; }
function incremented(&$a) { ++$a; }
function iterated(&$a, $all) { foreach ($all as $a) {} }
function keyed(&$a, $all) { foreach ($all as $k => $a) {} }
function aliased(&$a) { $b = &$a; $b = null; }
function longer(&$a) { $ab = 1; $a[] = $ab; }
/** @param-out int $a */
function declared(&$a) { $a[] = 1; }
"#,
        expect![[r#"
            function appends(&$a (written into)) @ 2:10-2:17
            function member(&$a (written into)) @ 3:10-3:16
            function captured(&$a (written into)) @ 4:10-4:18
            function compared(&$a (written into)) @ 5:10-5:18
            function unnamed(&$a) @ 6:10-6:17
            function assigned(&$a) @ 7:10-7:18
            function compound(&$a) @ 8:10-8:18
            function coalesced(&$a) @ 9:10-9:19
            function incremented(&$a) @ 10:10-10:21
            function iterated(&$a, $all) @ 11:10-11:18
            function keyed(&$a, $all) @ 12:10-12:15
            function aliased(&$a) @ 13:10-13:17
            function longer(&$a (written into)) @ 14:10-14:16
            function declared(&$a -> int) @ 16:10-16:18  [doc]
        "#]],
    );
}
