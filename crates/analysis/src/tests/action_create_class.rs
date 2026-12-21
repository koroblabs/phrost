//! `actions::create_class`: the file written for a name nothing declares.

use expect_test::{Expect, expect};
use phrost_harness::World;

use super::action_new_file::offered;

fn check(fixture: &str, expect: Expect) {
    expect.assert_eq(&offered(fixture, "Create ", |_| {}));
}

fn refused(fixture: &str, setup: impl FnOnce(&mut World)) {
    expect![[r#"
        (nothing offered)
    "#]]
    .assert_eq(&offered(fixture, "Create ", setup));
}

#[test]
fn a_new_expression_gives_the_class_a_constructor() {
    check(
        r#"
//- /src/Order.php
<?php
namespace App;

class Order {}

//- /src/Billing/Checkout.php
<?php

declare(strict_types=1);

namespace App\Billing;

use App\Order;

class Checkout
{
    private Order $last;

    public function pay(Order $order, ?string $note, $loose, Order ...$rest): void
    {
        new Rece@at@ipt($order, $this->last, 5, $note, $loose, label: 'x', $order, ...$rest);
    }
}
"#,
        expect![[r#"
            Create class Receipt
            ---- src/Billing/Receipt.php
            <?php

            declare(strict_types=1);

            namespace App\Billing;

            class Receipt
            {
                public function __construct(
                    private readonly \App\Order $order,
                    private readonly \App\Order $last,
                    private readonly int $value,
                    private readonly ?string $note,
                    private readonly mixed $loose,
                    private readonly string $label,
                    private readonly \App\Order $order2,
                ) {
                }
            }
        "#]],
    );
}

#[test]
fn an_implements_clause_asks_for_an_interface() {
    check(
        r#"
//- /src/Mailer.php
<?php
namespace App;

class Mailer implements
    \App\Contracts\Sen@at@ds
{
}
"#,
        expect![[r#"
            Create interface Sends
            ---- src/Contracts/Sends.php
            <?php

            namespace App\Contracts;

            interface Sends
            {
            }
        "#]],
    );
}

#[test]
fn an_interface_extends_an_interface() {
    check(
        r#"
//- /src/Mailer.php
<?php
namespace App;

interface Mailer extends Sen@at@ds {}
"#,
        expect![[r#"
            Create interface Sends
            ---- src/Sends.php
            <?php

            namespace App;

            interface Sends
            {
            }
        "#]],
    );
}

#[test]
fn a_use_in_a_class_body_asks_for_a_trait() {
    check(
        r#"
//- /src/Mailer.php
<?php
namespace App;

class Mailer
{
    use Concerns\Log@at@s;
}
"#,
        expect![[r#"
            Create trait Logs
            ---- src/Concerns/Logs.php
            <?php

            namespace App\Concerns;

            trait Logs
            {
            }
        "#]],
    );
}

#[test]
fn a_parent_class_is_a_class() {
    check(
        r#"
//- /src/Mailer.php
<?php
namespace App;

class Mailer extends Trans@at@port {}
"#,
        expect![[r#"
            Create class Transport
            ---- src/Transport.php
            <?php

            namespace App;

            class Transport
            {
            }
        "#]],
    );
}

#[test]
fn a_thrown_name_is_an_exception() {
    check(
        r#"
//- /src/Mailer.php
<?php
namespace App;

class Mailer
{
    public function send(): void
    {
        throw new Und@at@eliverable('nobody home');
    }
}
"#,
        expect![[r#"
            Create class Undeliverable
            ---- src/Undeliverable.php
            <?php

            namespace App;

            class Undeliverable extends \RuntimeException
            {
            }
        "#]],
    );
}

#[test]
fn a_caught_name_is_an_exception() {
    check(
        r#"
//- /src/Mailer.php
<?php
namespace App;

function send(): void
{
    try {
    } catch (\RuntimeException | Und@at@eliverable $e) {
    }
}
"#,
        expect![[r#"
            Create class Undeliverable
            ---- src/Undeliverable.php
            <?php

            namespace App;

            class Undeliverable extends \RuntimeException
            {
            }
        "#]],
    );
}

#[test]
fn an_attribute_declares_itself_one() {
    check(
        r#"
//- /src/Mailer.php
<?php
namespace App;

#[Que@at@ued(5)]
class Mailer {}
"#,
        expect![[r#"
            Create class Queued
            ---- src/Queued.php
            <?php

            namespace App;

            #[\Attribute]
            class Queued
            {
                public function __construct(
                    private readonly int $value,
                ) {
                }
            }
        "#]],
    );
}

#[test]
fn a_static_access_is_a_class() {
    check(
        r#"
//- /src/Mailer.php
<?php
namespace App;

function send(): string
{
    return Sta@at@tus::Sent;
}
"#,
        expect![[r#"
            Create class Status
            ---- src/Status.php
            <?php

            namespace App;

            class Status
            {
            }
        "#]],
    );
}

#[test]
fn a_use_line_takes_the_kind_the_file_gives_the_name() {
    check(
        r#"
//- /src/Mailer.php
<?php
namespace App;

use App\Contracts\Sen@at@ds;

class Mailer implements Sends {}
"#,
        expect![[r#"
            Create interface Sends
            ---- src/Contracts/Sends.php
            <?php

            namespace App\Contracts;

            interface Sends
            {
            }
        "#]],
    );
}

#[test]
fn drupal_lays_the_file_out_its_own_way() {
    expect![[r#"
        Create class Envelope
        ---- src/Envelope.php
        <?php

        namespace App;

        /**
         * Defines the Envelope class.
         */
        class Envelope {

          /**
           * Constructs a new Envelope object.
           */
          public function __construct(
            private readonly int $value,
          ) {}

        }
    "#]]
    .assert_eq(&offered(
        r#"
//- /src/Mailer.php
<?php

namespace App;

function send(): void {
  new Envel@at@ope(3);
}
"#,
        "Create ",
        |world| world.set_house_style("drupal"),
    ));
}

#[test]
fn a_name_no_rule_places_is_offered_nothing() {
    refused(
        r#"
//- /src/Mailer.php
<?php
namespace App;

new \Vendor\Pack@at@age\Thing();
"#,
        |_| {},
    );
}

#[test]
fn a_dependency_directory_is_never_written_into() {
    refused(
        r#"
//- /src/Mailer.php
<?php
namespace App;

new \Acme\Core\Thi@at@ng();
"#,
        |world| {
            world.set_namespace_rules(&[("Acme\\Core\\", "web/core/lib"), ("App\\", "src")]);
            world.set_dependency_paths(&["web/core"]);
        },
    );
}

#[test]
fn a_vendor_package_is_never_written_into() {
    refused(
        r#"
//- /src/Mailer.php
<?php
namespace App;

new \Acme\Kit\Thi@at@ng();
"#,
        |world| world.set_namespace_rules(&[("Acme\\Kit\\", "vendor/acme/kit/src")]),
    );
}

#[test]
fn a_file_already_there_is_offered_nothing() {
    refused(
        r#"
//- /src/Envelope.php
<?php
namespace App;

function envelope(): void {}

//- /src/Mailer.php
<?php
namespace App;

new Envel@at@ope();
"#,
        |_| {},
    );
}

#[test]
fn a_declared_name_is_offered_nothing() {
    refused(
        r#"
//- /src/Mailer.php
<?php
namespace App;

class Envelope {}

new Envel@at@ope();
"#,
        |_| {},
    );
}
