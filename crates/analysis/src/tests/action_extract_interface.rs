//! `actions::extract_interface`: the created interface and the class that now implements it.

use expect_test::{Expect, expect};

use super::action_new_file::offered;

fn check(fixture: &str, expect: Expect) {
    expect.assert_eq(&offered(fixture, "Extract an interface", |_| {}));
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
fn public_methods_are_copied_with_their_docblocks_and_the_imports_they_need() {
    check(
        r#"
//- /src/Row.php
<?php
namespace Vendor;

class Row {}

//- /src/Mailer.php
<?php

declare(strict_types=1);

namespace App;

use Vendor\Row;
use Vendor\Row as Line;
use Vendor\Sender;
use Vendor\Envelope;
use Vendor\Unused;
use Vendor\Failure;
use const Vendor\LIMIT;

class Ma@at@iler
{
    public const RETRIES = 3;

    public function __construct(private Sender $sender) {}

    public function __toString(): string
    {
        return '';
    }

    /**
     * Sends one row, then the self it was.
     *
     * @param Row $row
     *   The row to send.
     * @return self
     * @throws Failure
     */
    #[\Override]
    final public function send(Row $row, int &$tries = LIMIT, Envelope ...$rest): self
    {
        $unused = new Unused();
        return $this;
    }

    public static function make(?Line $from = null, string $mode = self::RETRIES): static // built
    {
        return new static(new Sender());
    }

    /** @phpstan-return array<int, self> */
    function all(): array
    {
        return [];
    }

    protected function hidden(): void {}

    private function secret(): void {}
}
"#,
        expect![[r#"
            Extract an interface from Mailer
            ---- src/MailerInterface.php
            <?php

            declare(strict_types=1);

            namespace App;

            use Vendor\Row;
            use Vendor\Row as Line;
            use Vendor\Envelope;
            use Vendor\Failure;
            use const Vendor\LIMIT;

            interface MailerInterface
            {
                /**
                 * Sends one row, then the self it was.
                 *
                 * @param Row $row
                 *   The row to send.
                 * @return Mailer
                 * @throws Failure
                 */
                public function send(Row $row, int &$tries = LIMIT, Envelope ...$rest): Mailer;

                public static function make(?Line $from = null, string $mode = Mailer::RETRIES): static;

                /** @phpstan-return array<int, Mailer> */
                function all(): array;
            }
            ----
            <?php

            declare(strict_types=1);

            namespace App;

            use Vendor\Row;
            use Vendor\Row as Line;
            use Vendor\Sender;
            use Vendor\Envelope;
            use Vendor\Unused;
            use Vendor\Failure;
            use const Vendor\LIMIT;

            class Mailer implements MailerInterface
            {
                public const RETRIES = 3;

                public function __construct(private Sender $sender) {}

                public function __toString(): string
                {
                    return '';
                }

                /**
                 * Sends one row, then the self it was.
                 *
                 * @param Row $row
                 *   The row to send.
                 * @return self
                 * @throws Failure
                 */
                #[\Override]
                final public function send(Row $row, int &$tries = LIMIT, Envelope ...$rest): self
                {
                    $unused = new Unused();
                    return $this;
                }

                public static function make(?Line $from = null, string $mode = self::RETRIES): static // built
                {
                    return new static(new Sender());
                }

                /** @phpstan-return array<int, self> */
                function all(): array
                {
                    return [];
                }

                protected function hidden(): void {}

                private function secret(): void {}
            }
        "#]],
    );
}

#[test]
fn an_existing_implements_list_is_appended_to() {
    check(
        r#"
//- /src/Base.php
<?php
namespace App;

class Base {}

//- /src/Named.php
<?php
namespace App;

interface Named {}

//- /src/Repo.php
<?php
namespace App;

class Re@at@po extends Base implements Named
{
    public function find(int $id): ?object
    {
        return null;
    }
}
"#,
        expect![[r#"
            Extract an interface from Repo
            ---- src/RepoInterface.php
            <?php

            namespace App;

            interface RepoInterface
            {
                public function find(int $id): ?object;
            }
            ----
            <?php
            namespace App;

            class Repo extends Base implements Named, RepoInterface
            {
                public function find(int $id): ?object
                {
                    return null;
                }
            }
        "#]],
    );
}

#[test]
fn a_drupal_file_gets_the_drupal_layout() {
    let fixture = r#"
//- /src/Repo.php
<?php
namespace App;

class Re@at@po {

  public function find(int $id): void {
  }

}
"#;
    expect![[r#"
        Extract an interface from Repo
        ---- src/RepoInterface.php
        <?php

        namespace App;

        /**
         * Defines the interface for Repo.
         */
        interface RepoInterface {

          public function find(int $id): void;

        }
        ----
        <?php
        namespace App;

        class Repo implements RepoInterface {

          public function find(int $id): void {
          }

        }
    "#]]
    .assert_eq(&offered(fixture, "Extract an interface", |world| {
        world.set_house_style("drupal");
    }));
}

#[test]
fn a_class_with_no_public_method_offers_nothing() {
    refused(
        r#"
//- /src/Repo.php
<?php
namespace App;

class Re@at@po
{
    public function __construct() {}

    protected function find(): void {}
}
"#,
    );
}

#[test]
fn an_interface_name_already_declared_offers_nothing() {
    refused(
        r#"
//- /src/Contracts.php
<?php
namespace App;

interface RepoInterface {}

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
fn a_file_already_at_the_interface_path_offers_nothing() {
    refused(
        r#"
//- /src/RepoInterface.php
<?php
namespace App;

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
fn an_anonymous_class_offers_nothing() {
    refused(
        r#"
//- /src/Repo.php
<?php
namespace App;

$repo = new cla@at@ss {
    public function find(): void {}
};
"#,
    );
}

#[test]
fn a_file_with_two_namespaces_offers_nothing() {
    refused(
        r#"
//- /src/Repo.php
<?php
namespace App;

class Re@at@po
{
    public function find(): void {}
}

namespace Other;
"#,
    );
}

#[test]
fn a_class_the_autoloader_would_not_find_offers_nothing() {
    refused(
        r#"
//- /src/Repo.php
<?php
namespace App\Moved;

class Re@at@po
{
    public function find(): void {}
}
"#,
    );
}

#[test]
fn a_class_its_file_is_not_named_after_offers_nothing() {
    refused(
        r#"
//- /src/Other.php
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
fn an_interface_name_an_import_already_binds_offers_nothing() {
    refused(
        r#"
//- /src/Repo.php
<?php
namespace App;

use Vendor\Contracts\RepoInterface;

class Re@at@po
{
    public function find(): void {}
}
"#,
    );
}

#[test]
fn a_signature_naming_the_parent_offers_nothing() {
    refused(
        r#"
//- /src/Base.php
<?php
namespace App;

class Base {}

//- /src/Repo.php
<?php
namespace App;

class Re@at@po extends Base
{
    public function find(): parent {}
}
"#,
    );
}
