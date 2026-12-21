//! A key a file asks about before it reads it.
//!
//! `if (Locator::hasService('greeter')) { Locator::service('greeter')->hello(); }` is how a module
//! uses another it does not depend on: the service is absent from this checkout and the branch for
//! that is written. Reported, it said nothing registers what the line above had just asked about.
//!
//! A key that nearly is a registered one stays reported. A misspelt test is a branch that never
//! runs, and nothing else would say so.

use expect_test::expect;

use super::diagnostics::check_framework;

fn registered(world: &mut phrost_harness::World) {
    let contracts = world.contracts_mut();
    contracts.bind_argument("Dep\\Locator", "service", 0, "", "service");
    contracts.bind_key_test("Dep\\Locator", "hasService", "service");
    contracts.add_unproduced(
        "Dep\\Locator",
        "service",
        phrost_model::BuiltinTy::Null,
        Some("the call asks for null"),
        Some(1),
    );
    contracts.catalog_entry("service", "app.mailer", Some("App\\Mailer"));
    contracts.close_catalog("service");
}

const LOCATOR: &str = r#"
//- /src/Locator.php
<?php
namespace Dep;

class Locator
{
    public static function service(string $id, int $absent = 0): ?object
    {
        return NULL;
    }

    public static function hasService(string $id): bool
    {
        return FALSE;
    }
}

//- /src/Mailer.php
<?php
namespace App;

class Mailer
{
    public function send(): void {}
}
"#;

fn check(body: &str, expected: expect_test::Expect) {
    check_framework(
        &format!("{LOCATOR}\n//- /src/caller.php\n<?php\nuse Dep\\Locator;\n{body}"),
        registered,
        expected,
    );
}

#[test]
fn an_id_the_file_asks_about_is_not_reported_where_it_is_read() {
    check(
        "if (Locator::hasService('greeter')) {\n    Locator::service('greeter');\n}\n\
         Locator::service('stranger');\n",
        expect![[r#"
            6:18-6:28 error [unknown-catalog-key] Nothing registers the service `stranger`
        "#]],
    );
}

#[test]
fn an_id_read_as_null_where_absent_is_not_reported() {
    check(
        "Locator::service('greeter', 1);\nLocator::service('stranger');\n",
        expect![[r#"
            4:18-4:28 error [unknown-catalog-key] Nothing registers the service `stranger`
        "#]],
    );
}

#[test]
fn a_misspelling_of_a_registered_id_is_reported_at_the_test_too() {
    check(
        "if (Locator::hasService('app.mailr')) {\n    Locator::service('app.mailr');\n}\n",
        expect![[r#"
            3:25-3:36 warning [unknown-catalog-key] No service is registered as `app.mailr`. Did you mean `app.mailer`?
            4:22-4:33 warning [unknown-catalog-key] No service is registered as `app.mailr`. Did you mean `app.mailer`?
        "#]],
    );
}

/// What the test returns is its own `bool`, not what the key names.
#[test]
fn asking_about_a_registered_id_does_not_hand_back_the_service() {
    check(
        "Locator::hasService('app.mailer')->send();\n",
        expect![[r#"
            3:36-3:40 error [non-object-receiver] Cannot call method send() on bool
        "#]],
    );
}
