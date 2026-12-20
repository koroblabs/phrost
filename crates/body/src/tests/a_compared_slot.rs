//! `$event['type'] === 'click'` read about `$event`: which arms of a union of shapes it can be.
//!
//! The claim carries the key and the literal rather than a type, because which arms list which
//! values is the declaration's to say. Both polarities, and the loose pair a `switch` compares
//! with marked as loose, since whether the literal spells a number is in its text.

use expect_test::expect;

use super::check;

#[test]
fn an_identity_on_a_slot_is_a_claim_about_the_container() {
    check(
        r#"<?php
function run(array $event): void
{
    if ($event['type'] === 'click') {
        $e$0vent;
    }
}
"#,
        "event",
        expect!["$event whose ['type'] === string"],
    );
}

#[test]
fn the_branch_it_failed_on_rules_the_value_out() {
    check(
        r#"<?php
function run(array $event): void
{
    if ($event['type'] !== 'key') {
        return;
    }
    $e$0vent;
}
"#,
        "event",
        expect!["$event whose ['type'] === string"],
    );
}

#[test]
fn a_switch_case_compares_loosely() {
    check(
        r#"<?php
function run(array $event): void
{
    switch ($event['code']) {
        case 3:
            $e$0vent;
            break;
    }
}
"#,
        "event",
        expect!["$event whose ['code'] == int"],
    );
}
