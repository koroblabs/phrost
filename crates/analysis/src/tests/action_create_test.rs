//! `actions::create_test`: the test class written for a class.

use expect_test::{Expect, expect};

use super::action_new_file::offered;

/// PHPUnit's base, as a dependency the project has installed.
const PHPUNIT: &str = r#"
//- /vendor/phpunit/TestCase.php
<?php
namespace PHPUnit\Framework;

abstract class TestCase {}
"#;

fn check(fixture: &str, expect: Expect) {
    let fixture = format!("{PHPUNIT}{fixture}");
    expect.assert_eq(&offered(&fixture, "Create a test", |_| {}));
}

fn refused(fixture: &str) {
    check(
        fixture,
        expect![[r#"
        (nothing offered)
    "#]],
    );
}

#[test]
fn a_test_mirrors_the_class_below_the_tests_rule() {
    check(
        r#"
//- /src/Billing/Invoice.php
<?php

declare(strict_types=1);

namespace App\Billing;

class Inv@at@oice
{
    public function __construct() {}

    public function __get(string $name): mixed
    {
        return null;
    }

    public function total(): int
    {
        return 0;
    }

    public static function empty(): static
    {
        return new static();
    }

    private function round(): void {}
}
"#,
        expect![[r#"
            Create a test for Invoice
            ---- tests/Billing/InvoiceTest.php
            <?php

            declare(strict_types=1);

            namespace App\Tests\Billing;

            use PHPUnit\Framework\TestCase;

            final class InvoiceTest extends TestCase
            {
                public function testTotal(): void
                {
                    self::markTestIncomplete();
                }

                public function testEmpty(): void
                {
                    self::markTestIncomplete();
                }
            }
        "#]],
    );
}

#[test]
fn a_unit_rule_is_preferred() {
    let fixture = format!(
        "{PHPUNIT}{}",
        r#"
//- /src/Repo.php
<?php
namespace App;

class Re@at@po
{
    public function find(): void {}
}
"#
    );
    expect![[r#"
        Create a test for Repo
        ---- tests/Unit/RepoTest.php
        <?php

        namespace App\Tests\Unit;

        use PHPUnit\Framework\TestCase;

        final class RepoTest extends TestCase
        {
            public function testFind(): void
            {
                self::markTestIncomplete();
            }
        }
    "#]]
    .assert_eq(&offered(&fixture, "Create a test", |world| {
        world.set_namespace_rules(&[
            ("App\\", "src"),
            ("App\\Tests\\", "tests"),
            ("App\\Tests\\Unit\\", "tests/Unit"),
        ]);
    }));
}

#[test]
fn a_frameworks_layout_puts_the_test_beside_the_package() {
    let fixture = r#"
//- /core/TestCase.php
<?php
namespace Acme\Tests;

abstract class UnitTestCase {}

//- /modules/shop/src/Cart/Total.php
<?php
namespace Acme\shop\Cart;

class Tot@at@al {

  public function sum(): int {
    return 0;
  }

}
"#;
    expect![[r#"
        Create a test for Total
        ---- modules/shop/tests/src/Unit/Cart/TotalTest.php
        <?php

        namespace Acme\Tests\shop\Unit\Cart;

        use Acme\Tests\UnitTestCase;

        /**
         * Tests Total.
         */
        final class TotalTest extends UnitTestCase {

          /**
           * Tests sum().
           */
          public function testSum(): void {
            self::markTestIncomplete();
          }

        }
    "#]]
    .assert_eq(&offered(fixture, "Create a test", |world| {
        world.set_namespace_rules(&[("Acme\\shop\\", "modules/shop/src")]);
        world.set_test_layout("Acme\\", "Acme\\Tests\\UnitTestCase");
        world.set_house_style("drupal");
    }));
}

#[test]
fn a_project_without_the_base_class_offers_nothing() {
    let fixture = r#"
//- /src/Repo.php
<?php
namespace App;

class Re@at@po
{
    public function find(): void {}
}
"#;
    expect![[r#"
        (nothing offered)
    "#]]
    .assert_eq(&offered(fixture, "Create a test", |_| {}));
}

#[test]
fn a_class_no_tests_rule_reaches_offers_nothing() {
    let fixture = format!(
        "{PHPUNIT}{}",
        r#"
//- /src/Repo.php
<?php
namespace App;

class Re@at@po
{
    public function find(): void {}
}
"#
    );
    expect![[r#"
        (nothing offered)
    "#]]
    .assert_eq(&offered(&fixture, "Create a test", |world| {
        world.set_namespace_rules(&[("App\\", "src")]);
    }));
}

#[test]
fn a_test_class_already_declared_offers_nothing() {
    refused(
        r#"
//- /tests/AllTests.php
<?php
namespace App\Tests;

class RepoTest {}

//- /src/Repo.php
<?php
namespace App;

class Re@at@po
{
    public function find(): void {}
}
"#,
    );
}

#[test]
fn a_file_already_at_the_test_path_offers_nothing() {
    refused(
        r#"
//- /tests/RepoTest.php
<?php
namespace App\Tests;

function helper(): void {}

//- /src/Repo.php
<?php
namespace App;

class Re@at@po
{
    public function find(): void {}
}
"#,
    );
}

#[test]
fn an_abstract_class_offers_nothing() {
    refused(
        r#"
//- /src/Repo.php
<?php
namespace App;

abstract class Re@at@po
{
    public function find(): void {}
}
"#,
    );
}

#[test]
fn an_interface_offers_nothing() {
    refused(
        r#"
//- /src/Repo.php
<?php
namespace App;

interface Re@at@po
{
    public function find(): void;
}
"#,
    );
}

#[test]
fn a_trait_offers_nothing() {
    refused(
        r#"
//- /src/Repo.php
<?php
namespace App;

trait Re@at@po
{
    public function find(): void {}
}
"#,
    );
}

#[test]
fn an_enum_offers_nothing() {
    refused(
        r#"
//- /src/Repo.php
<?php
namespace App;

enum Re@at@po
{
    public function find(): void {}
}
"#,
    );
}

#[test]
fn a_class_among_the_tests_offers_nothing() {
    let fixture = format!(
        "{PHPUNIT}{}",
        r#"
//- /tests/Support.php
<?php
namespace App\Tests;

class Supp@at@ort
{
    public function find(): void {}
}
"#
    );
    expect![[r#"
        (nothing offered)
    "#]]
    .assert_eq(&offered(&fixture, "Create a test", |world| {
        world.set_namespace_rules(&[("App\\Tests\\", "tests"), ("App\\Tests\\Tests\\", "more")]);
    }));
}
