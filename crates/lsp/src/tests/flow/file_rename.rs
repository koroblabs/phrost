//! Moving a file, which under PSR-4 is a rename of the class it holds.
//!
//! Two halves that look like one feature and take opposite edits. A new *basename* renames the
//! class, so every mention of it changes -- and a qualified mention changes in the same way it
//! does for an ordinary rename, at its last segment. A new *directory* changes the namespace, so
//! the file's own `namespace` line moves and every mention that names the class outright has to
//! name the new place -- while a bare mention must not, because it leans on an import that this
//! same edit is fixing.

use expect_test::expect;
use serde_json::json;

use crate::tests::Fixture;
use crate::tests::flow::render_edits;

/// One class, reached three ways: through an import, fully qualified, and bare.
const MOVEABLE: &str = r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src/"}}}
//- /src/Repo.php
<?php
namespace App;

class Repo
{
    public function find(): int { return 1; }
}
//- /src/Service.php
<?php
namespace App;

use App\Repo;

class Service
{
    public function run(Repo $repo): int
    {
        return $repo->find() + \App\Repo::COUNT;
    }
}
"#;

#[tokio::test]
async fn a_new_basename_renames_the_class_everywhere_it_is_written() {
    let mut server = Fixture::new(MOVEABLE);
    server.initialize(false, false).await;
    server.initialized().await;

    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [{
                "oldUri": server.uri("src/Repo.php"),
                "newUri": server.uri("src/Account.php"),
            }]}),
        )
        .await;

    // The declaration, the import's last segment, the type hint, and the last segment of the
    // qualified path -- the same edits `textDocument/rename` makes, from a different question.
    expect![[r#"
        [
            "Repo.php 3:6-3:10 -> Account",
            "Service.php 3:8-3:12 -> Account",
            "Service.php 7:24-7:28 -> Account",
            "Service.php 9:36-9:40 -> Account",
        ]
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}

#[tokio::test]
async fn a_new_directory_moves_the_namespace_and_the_names_that_spell_it_out() {
    let mut server = Fixture::new(MOVEABLE);
    server.initialize(false, false).await;
    server.initialized().await;

    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [{
                "oldUri": server.uri("src/Repo.php"),
                "newUri": server.uri("src/Sub/Repo.php"),
            }]}),
        )
        .await;

    // The `namespace` line, the import, and the fully-qualified use. The `Repo` in the type hint
    // is deliberately absent: it resolves through the import above it, which this edit has just
    // pointed at the new place, and writing a qualified name there would resolve relative to the
    // namespace it sits in.
    expect![[r#"
        [
            "Repo.php 1:10-1:13 -> App\\Sub",
            "Service.php 3:4-3:12 -> App\\Sub\\Repo",
            "Service.php 9:31-9:40 -> \\App\\Sub\\Repo",
        ]
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}

/// Two classes in one namespace using each other with no `use` line, because they never needed
/// one -- which is what a move turns into a bug.
const SHARED_NAMESPACE: &str = r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src/"}}}
//- /src/Repo.php
<?php
namespace App;

class Repo
{
    public function helper(): Helper { return new Helper(); }
}
//- /src/Helper.php
<?php
namespace App;

class Helper {}
//- /src/Service.php
<?php
namespace App;

class Service
{
    public function run(Repo $repo): int { return 1; }
}
"#;

#[tokio::test]
async fn a_file_that_used_the_class_by_sharing_its_namespace_is_given_an_import() {
    let mut server = Fixture::new(SHARED_NAMESPACE);
    server.initialize(false, false).await;
    server.initialized().await;

    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [{
                "oldUri": server.uri("src/Repo.php"),
                "newUri": server.uri("src/Sub/Repo.php"),
            }]}),
        )
        .await;

    // `Service` wrote `Repo` bare and imported it nowhere: it resolved by sharing the namespace,
    // and the move is what ends that. Without the added line this rename introduces the bug it
    // exists to prevent -- and `Repo` itself gets one for `Helper`, which is the same break seen
    // from inside the file that is moving.
    expect![[r#"
        [
            "Repo.php 1:10-1:13 -> App\\Sub",
            "Repo.php 1:14-1:14 -> \nuse App\\Helper;",
            "Service.php 1:14-1:14 -> \nuse App\\Sub\\Repo;",
        ]
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}

#[tokio::test]
async fn a_move_within_the_same_namespace_gives_nobody_an_import() {
    // Renaming without moving breaks no bare name, so the pass that writes imports must not run.
    let mut server = Fixture::new(SHARED_NAMESPACE);
    server.initialize(false, false).await;
    server.initialized().await;

    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [{
                "oldUri": server.uri("src/Repo.php"),
                "newUri": server.uri("src/Store.php"),
            }]}),
        )
        .await;

    expect![[r#"
        [
            "Repo.php 3:6-3:10 -> Store",
            "Service.php 5:24-5:28 -> Store",
        ]
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}

#[tokio::test]
async fn a_move_that_changes_neither_half_of_the_name_asks_for_nothing() {
    let mut server = Fixture::new(MOVEABLE);
    server.initialize(false, false).await;
    server.initialized().await;

    // Same directory, same basename: the client is telling us about a move that is not one.
    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [{
                "oldUri": server.uri("src/Repo.php"),
                "newUri": server.uri("src/Repo.php"),
            }]}),
        )
        .await;

    expect![[r#"
        []
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}

#[tokio::test]
async fn a_file_that_declares_no_class_of_its_own_name_is_left_alone() {
    // A procedural include, a script, a file holding a differently-named class: PSR-4 never
    // reaches any of them by name, so there is nothing a path can say about what they declare.
    let mut server = Fixture::new(
        r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src/"}}}
//- /src/Helpers.php
<?php
namespace App;

function helper(): int { return 1; }
"#,
    );
    server.initialize(false, false).await;
    server.initialized().await;

    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [{
                "oldUri": server.uri("src/Helpers.php"),
                "newUri": server.uri("src/Tools.php"),
            }]}),
        )
        .await;

    expect![[r#"
        []
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}

/// A file that declares several classes takes all of them with it.
///
/// A PHP file may declare more than one, and a test file with its fixtures beside it is the
/// ordinary case. Every one of them moves, so a bare name reaching a *neighbour in the same file*
/// needs no import -- and offering one is not merely redundant: PHP refuses `use
/// App\Support\Helper;` in a file that declares `Helper`, with `Cannot use ... as Helper because
/// the name is already in use`, and the file stops loading. Written against the class the file is
/// named after alone, this offered exactly that on two of Laravel's test files, and `php -l` over
/// the result is what said so.
const SEVERAL_IN_ONE_FILE: &str = r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src/"}}}
//- /src/Support/Cases.php
<?php
namespace App\Support;

class Cases
{
    public function make(): Helper
    {
        return new Helper(new Outside());
    }
}

class Helper
{
}
//- /src/Support/Outside.php
<?php
namespace App\Support;

class Outside
{
}
"#;

#[tokio::test]
async fn a_neighbour_declared_in_the_moved_file_needs_no_import() {
    let mut server = Fixture::new(SEVERAL_IN_ONE_FILE);
    server.initialize(false, false).await;
    server.initialized().await;

    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [{
                "oldUri": server.uri("src/Support/Cases.php"),
                "newUri": server.uri("src/Support/Deep/Cases.php"),
            }]}),
        )
        .await;

    // `Outside` stays behind and needs the import; `Helper` travels and must not get one.
    expect![[r#"
        [
            "Cases.php 1:10-1:21 -> App\\Support\\Deep",
            "Cases.php 1:22-1:22 -> \nuse App\\Support\\Outside;",
        ]
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}

/// A directory of three classes that lean on each other, one of them a level further down, with a
/// neighbour left behind and a caller outside.
const DIRECTORY: &str = r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src/"}}}
//- /src/Billing/Invoice.php
<?php
namespace App\Billing;

use App\Billing\Parts\Line;
use App\Clock;

class Invoice
{
    public function lines(Clock $clock, Total $total): Line { return new Line(); }
}
//- /src/Billing/Total.php
<?php
namespace App\Billing;

class Total
{
    public function of(Invoice $invoice): \App\Billing\Total { return $this; }
}
//- /src/Billing/Parts/Line.php
<?php
namespace App\Billing\Parts;

class Line
{
}
//- /src/Clock.php
<?php
namespace App;

class Clock
{
}
//- /src/Shop.php
<?php
namespace App;

use App\Billing\Invoice;
use App\Billing\Total;

class Shop
{
    public function sell(Invoice $invoice, Total $total): void {}
}
"#;

/// Every namespace line and every import, and no `use` between the classes that moved together:
/// they share a namespace on both sides of the move.
#[tokio::test]
async fn a_renamed_directory_moves_every_class_below_it() {
    let mut server = Fixture::new(DIRECTORY);
    server.initialize(false, false).await;
    server.initialized().await;

    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [{
                "oldUri": server.uri("src/Billing"),
                "newUri": server.uri("src/Accounts/Ledger"),
            }]}),
        )
        .await;

    expect![[r#"
        [
            "Invoice.php 1:10-1:21 -> App\\Accounts\\Ledger",
            "Invoice.php 3:4-3:26 -> App\\Accounts\\Ledger\\Parts\\Line",
            "Line.php 1:10-1:27 -> App\\Accounts\\Ledger\\Parts",
            "Shop.php 3:4-3:23 -> App\\Accounts\\Ledger\\Invoice",
            "Shop.php 4:4-4:21 -> App\\Accounts\\Ledger\\Total",
            "Total.php 1:10-1:21 -> App\\Accounts\\Ledger",
            "Total.php 5:42-5:60 -> \\App\\Accounts\\Ledger\\Total",
        ]
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}

/// Two classes leave a namespace a third one used them from bare. Both imports are one edit: the
/// two would land at one offset, and which goes first would be the client's choice.
#[tokio::test]
async fn two_classes_moved_out_are_imported_in_one_edit() {
    let mut server = Fixture::new(
        r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src/"}}}
//- /src/One.php
<?php
namespace App;

class One
{
    public function two(Two $two, Stays $stays): void {}
}
//- /src/Two.php
<?php
namespace App;

class Two
{
}
//- /src/Stays.php
<?php
namespace App;

class Stays
{
    public function both(One $one, Two $two): void {}
}
"#,
    );
    server.initialize(false, false).await;
    server.initialized().await;

    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [
                { "oldUri": server.uri("src/One.php"), "newUri": server.uri("src/Sub/One.php") },
                { "oldUri": server.uri("src/Two.php"), "newUri": server.uri("src/Sub/Two.php") },
            ]}),
        )
        .await;

    expect![[r#"
        [
            "One.php 1:10-1:13 -> App\\Sub",
            "One.php 1:14-1:14 -> \nuse App\\Stays;",
            "Stays.php 1:14-1:14 -> \nuse App\\Sub\\One;\nuse App\\Sub\\Two;",
            "Two.php 1:10-1:13 -> App\\Sub",
        ]
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}

/// An interface and an enum are found by their path the way a class is, and a service file names
/// the class where no PHP does.
#[tokio::test]
async fn an_interface_an_enum_and_a_service_file_follow_the_move() {
    let mut server = Fixture::new(
        r#"
//- /composer.json
{}
//- /web/core/lib/Drupal.php
<?php
class Drupal {}
//- /web/modules/custom/shop/shop.info.yml
name: Shop
//- /web/modules/custom/shop/shop.services.yml
services:
  shop.till:
    class: Drupal\shop\Pay\Till
  Drupal\shop\Pay\Till:
    arguments: ['@shop.till']
  shop.counter:
    class: \Drupal\shop\Counter
    arguments: ['@Drupal\shop\Pay\Till', '@?Drupal\shop\Pay\Till']
    alias: Drupal\shop\Pay\Till
//- /web/modules/custom/shop/src/Pay/Till.php
<?php
namespace Drupal\shop\Pay;

class Till implements TillInterface
{
}
//- /web/modules/custom/shop/src/Pay/TillInterface.php
<?php
namespace Drupal\shop\Pay;

interface TillInterface
{
}
//- /web/modules/custom/shop/src/Pay/Coin.php
<?php
namespace Drupal\shop\Pay;

enum Coin
{
    case Penny;
}
//- /web/modules/custom/shop/src/Counter.php
<?php
namespace Drupal\shop;

use Drupal\shop\Pay\Coin;
use Drupal\shop\Pay\TillInterface;

class Counter
{
    public function open(TillInterface $till, Coin $coin): void
    {
        \Drupal::service('Drupal\shop\Pay\Till');
    }
}
"#,
    );
    server.initialize(false, false).await;
    server.initialized().await;

    let edit = server
        .request(
            "workspace/willRenameFiles",
            json!({ "files": [{
                "oldUri": server.uri("web/modules/custom/shop/src/Pay"),
                "newUri": server.uri("web/modules/custom/shop/src/Cash"),
            }]}),
        )
        .await;

    expect![[r#"
        [
            "Coin.php 1:10-1:25 -> Drupal\\shop\\Cash",
            "Counter.php 10:26-10:46 -> Drupal\\shop\\Cash\\Till",
            "Counter.php 3:4-3:24 -> Drupal\\shop\\Cash\\Coin",
            "Counter.php 4:4-4:33 -> Drupal\\shop\\Cash\\TillInterface",
            "Till.php 1:10-1:25 -> Drupal\\shop\\Cash",
            "TillInterface.php 1:10-1:25 -> Drupal\\shop\\Cash",
            "shop.services.yml 2:11-2:31 -> Drupal\\shop\\Cash\\Till",
            "shop.services.yml 3:2-3:22 -> Drupal\\shop\\Cash\\Till",
            "shop.services.yml 7:18-7:38 -> Drupal\\shop\\Cash\\Till",
            "shop.services.yml 7:44-7:64 -> Drupal\\shop\\Cash\\Till",
        ]
    "#]]
    .assert_debug_eq(&render_edits(&edit));
}
