//! `/**` typed above a declaration offers its whole docblock.

use expect_test::{Expect, expect};
use phrost_harness::World;

use super::{Query, check_with};

fn check(fixture: &str, expect: Expect) {
    check_with(fixture, &[Query::completion("typed", "at")], |_| {}, expect);
}

fn refused(fixture: &str) {
    check(
        fixture,
        expect![[r#"
            typed
            - (nothing offered)
        "#]],
    );
}

#[test]
fn a_method_gets_its_tags_and_what_it_throws() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

class Missing extends \Exception {}

class Ledger
{
    /** @at@*/
    public function balance(int $account, ?string $currency = null): float
    {
        if ($account < 0) {
            throw new Missing();
        }
        return 0.0;
    }
}
"#,
        expect![[r#"
            typed
            - /** … */ [keyword]  Document balance()  insert `\n     * Balances.|\n     *\n     * @param int $account The account.\n     * @param ?string $currency The currency.\n     * @return float The float.\n     * @throws \App\Missing Thrown when the operation fails.\n     */`
            - ... and the client must ask again
            - accepting the first leaves `/**\n     * Balances.|\n     *\n     * @param int $account The account.\n     * @param ?string $currency The currency.\n     * @return float The float.\n     * @throws \App\Missing Thrown when the operation fails.\n     */`
        "#]],
    );
}

#[test]
fn the_cursor_right_behind_the_opening_is_enough() {
    check(
        r#"
//- /src/money.php
<?php

/**@at@ */
function round_up(float $amount): int
{
    return (int) ceil($amount);
}
"#,
        expect![[r#"
            typed
            - /** … */ [keyword]  Document round_up()  insert `\n * Rounds up.|\n *\n * @param float $amount The amount.\n * @return int The int.\n */`
            - ... and the client must ask again
            - accepting the first leaves `/**\n * Rounds up.|\n *\n * @param float $amount The amount.\n * @return int The int.\n */`
        "#]],
    );
}

#[test]
fn drupal_lays_the_tags_out_its_own_way() {
    check_with(
        r#"
//- /modules/shop/shop.php
<?php

/** @at@ */
function shop_total(array $lines, int $tax): int {
  return $tax;
}
"#,
        &[Query::completion("typed", "at")],
        |world: &mut World| world.set_house_style("drupal"),
        expect![[r#"
            typed
            - /** … */ [keyword]  Document shop_total()  insert `\n * Shops total.|\n *\n * @param array $lines\n *   The lines.\n * @param int $tax\n *   The tax.\n *\n * @return int\n *   The int.\n */`
            - ... and the client must ask again
            - accepting the first leaves `/**\n * Shops total.|\n *\n * @param array $lines\n *   The lines.\n * @param int $tax\n *   The tax.\n *\n * @return int\n *   The int.\n */`
        "#]],
    );
}

#[test]
fn a_file_docblock_above_does_not_stand_for_the_function() {
    check(
        r#"
//- /src/hooks.php
<?php

/**
 * @file
 * Hooks of the shop.
 */

/** @at@ */
function shop_cron(): void {}
"#,
        expect![[r#"
            typed
            - /** … */ [keyword]  Document shop_cron()  insert `\n * Shops cron.|\n */`
            - ... and the client must ask again
            - accepting the first leaves `/**\n * Shops cron.|\n */`
        "#]],
    );
}

#[test]
fn a_declaration_already_documented_is_offered_nothing() {
    refused(
        r#"
//- /src/money.php
<?php

/** Rounds it. */
/** @at@ */
function round_up(float $amount): int
{
    return 1;
}
"#,
    );
}

#[test]
fn a_docblock_with_words_in_it_is_offered_nothing() {
    refused(
        r#"
//- /src/money.php
<?php

/** Rounds @at@ */
function round_up(float $amount): int
{
    return 1;
}
"#,
    );
}

#[test]
fn a_docblock_above_nothing_to_document_is_offered_nothing() {
    refused(
        r#"
//- /src/money.php
<?php

class Money
{
    /** @at@ */
    private int $cents = 0;
}
"#,
    );
}

#[test]
fn a_comment_left_open_is_offered_nothing() {
    refused(
        r#"
//- /src/money.php
<?php

/**@at@
function round_up(float $amount): int
{
    return 1;
}
"#,
    );
}
