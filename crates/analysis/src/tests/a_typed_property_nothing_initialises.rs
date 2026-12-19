//! A typed property nothing initialises before it can be read, asked for.

use expect_test::expect;

use super::diagnostics::check_asked_for_with;

#[test]
fn a_typed_property_with_no_write_a_constructor_makes_is_reported() {
    // Every shape that initialises is here once, and two that do not: `$never`, and `$late`,
    // written only by a method nothing calls first. A write by a computed name may be to any
    // property, so `Settings` is quiet.
    check_asked_for_with(
        r#"
//- /vendor/framework/TestCase.php
<?php
namespace Framework;

abstract class TestCase {}

//- /src/app.php
<?php
namespace App;

class Repo {}

final class Service
{
    public string $never;
    public ?string $late;
    public string $defaulted = '';
    public $untyped;
    public static string $shared;
    public string $byConstructor;
    public string $byInit;
    public Repo $byFactory;

    public function __construct(private Repo $promoted)
    {
        $this->byConstructor = 'x';
        $this->init();
    }

    private function init(): void
    {
        $this->byInit = 'y';
    }

    public function later(): void
    {
        $this->late = 'z';
    }

    public static function create(Repo $repo): static
    {
        $instance = new static($repo);
        $instance->byFactory = $repo;
        return $instance;
    }
}

final class Settings
{
    public string $issuer;

    public function __construct(array $settings)
    {
        foreach ($settings as $key => $value) {
            $this->$key = $value;
        }
    }
}

abstract class Base
{
    protected string $leftToSubclasses;
}

class Test extends \Framework\TestCase
{
    private Repo $fixture;

    protected function setUp(): void
    {
        $this->fixture = new Repo();
    }
}

"#,
        &["uninitialized-property"],
        |world| world.set_initializing_method("Framework\\TestCase", "setUp"),
        expect![[r#"
            8:19-8:25 warning [uninitialized-property] $never is typed and nothing initialises it: reading it before a write is an Error. Give it a default or assign it in the constructor
            9:20-9:25 warning [uninitialized-property] $late is typed and nothing initialises it: reading it before a write is an Error. Give it a default or assign it in the constructor
        "#]],
    );
}

#[test]
fn set_up_initialises_only_where_a_framework_says_it_runs_first() {
    // The control for the test above: the same class, and no framework stating that `setUp()` is
    // called first, so it is an ordinary method and its write initialises nothing.
    check_asked_for_with(
        r#"
//- /src/app.php
<?php
namespace App;

class Repo {}

class Test
{
    private Repo $fixture;

    protected function setUp(): void
    {
        $this->fixture = new Repo();
    }
}
"#,
        &["uninitialized-property"],
        |_| {},
        expect![[r#"
            8:18-8:26 warning [uninitialized-property] $fixture is typed and nothing initialises it: reading it before a write is an Error. Give it a default or assign it in the constructor
        "#]],
    );
}
