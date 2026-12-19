//! A whole array literal written on only some of the paths to a read is not what every element
//! holds: the path that skipped it holds whatever the container held before. Symfony's
//! `RedisTagAwareAdapter` writes `$hosts = $this->getHosts();` and then `$hosts = [$host];` behind
//! an `instanceof`, and reading the literal as the answer typed every host as that one client. A
//! literal written after the branch still answers. One on each path answers nothing yet rather
//! than the last of them, which it used to: a union of records has no element to the reader, and
//! teaching it one exposed a guard by variable key that does not reach the slot -- `isset($parts[
//! $part])` leaves the null on Symfony's `HttpClientTrait`. Silence is the honest half until both
//! land together.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_branch_literal_blurs_the_elements_and_a_later_one_answers() {
    check_view(
        r#"
//- /src/a.php
<?php
class Pen {}
class Cup {}
function hosts(): array { return []; }

function skipped(Pen $p, bool $c): void
{
    $hosts = hosts();
    if ($c) {
        $hosts = [$p];
    }
    foreach ($hosts as $host) {
        $ho@skipped@st;
    }
}

function both(Pen $p, Cup $u, bool $c): void
{
    if ($c) {
        $hosts = [$p];
    } else {
        $hosts = [$u];
    }
    foreach ($hosts as $host) {
        $ho@both@st;
    }
}

function after(Pen $p, Cup $u, bool $c): void
{
    $hosts = hosts();
    if ($c) {
        $hosts = [$p];
    }
    $hosts = [$u];
    foreach ($hosts as $host) {
        $ho@after@st;
    }
}
"#,
        &[
            Query::variable_type("a literal on one path", "skipped"),
            Query::variable_type("a literal on each path, not the last of them", "both"),
            Query::variable_type("a literal after the branch", "after"),
        ],
        expect![[r#"
            a literal on one path
            - (no type)
            a literal on each path, not the last of them
            - (no type)
            a literal after the branch
            - Cup
        "#]],
    );
}
