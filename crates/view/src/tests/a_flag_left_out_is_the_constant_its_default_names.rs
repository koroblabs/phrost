//! A flag a call leaves out, whose default names a constant.
//!
//! `pathinfo(string $path, int $flags = PATHINFO_ALL)` returns an array for the whole set of flags
//! and a string for any one of them, and nearly every call writes no flags at all. Lowering reads
//! a default written in digits; one naming a constant has its value declared elsewhere, so the
//! test settled nothing and every `pathinfo($path)` read as the union of both branches. And once
//! the flags are settled, a link asking whether the path holds anything answers only yes -- a
//! `string` nothing proves filled is either shape, not the declaration's whole union again.
//!
//! Global, as the runtime's own functions are: a default is read as a global name, since a name
//! relative to the declaring namespace means nothing at the call.

use expect_test::expect;

use super::{Query, check_view};

const FIXTURE: &str = r#"
//- /src/split.php
<?php

const SPLIT_HEAD = 1;
const SPLIT_TAIL = 2;
const SPLIT_ALL = 3;

/**
 * @return ($flags is 3 ? ($path is non-empty-string ? array{head: string, tail: string} : array{head?: string, tail: string}) : string)
 */
function split_path(string $path, int $flags = SPLIT_ALL): array|string {}

/**
 * @param non-empty-string $known
 */
function run(string $path, string $known): void
{
    $w@whole@hole = split_path($path);
    $f@filled@illed = split_path($known);
    $o@one@ne = split_path($path, SPLIT_TAIL);
}
"#;

#[test]
fn the_default_constant_settles_the_flags() {
    check_view(
        FIXTURE,
        &[
            Query::variable_type("flags left out", "whole"),
            Query::variable_type("flags left out, path known filled", "filled"),
            Query::variable_type("one flag written", "one"),
        ],
        expect![[r#"
            flags left out
            - array{head: string, tail: string}|array{head?: string, tail: string}
            flags left out, path known filled
            - array{head: string, tail: string}
            one flag written
            - string
        "#]],
    );
}
