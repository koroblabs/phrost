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

#[test]
fn a_property_its_own_class_tests_for_absence_is_lazy() {
    // Each way of asking whether the property holds anything yet, once. Two controls stay reported:
    // `$eager`, written the same way and never asked about, and `$byCount`, whose `count()` reads
    // the property rather than asking -- lowering spells it like `empty()`, which is why `empty()`
    // is not one of the ways.
    check_asked_for_with(
        r#"
//- /src/app.php
<?php
namespace App;

final class Account
{
    private array $byIsset;
    private array $byCount;
    private string $byCoalesce;
    private string $byCoalesceAssign;
    private array $eager;

    public function rows(): array
    {
        if (!isset($this->byIsset)) {
            $this->byIsset = [];
        }
        return $this->byIsset;
    }

    public function names(): array
    {
        if (count($this->byCount) === 0) {
            $this->byCount = ['a'];
        }
        return $this->byCount;
    }

    public function label(): string
    {
        return $this->byCoalesce ?? 'none';
    }

    public function key(): string
    {
        return $this->byCoalesceAssign ??= 'k';
    }

    public function load(): array
    {
        $this->eager = [];
        return $this->eager;
    }
}
"#,
        &["uninitialized-property"],
        |_| {},
        expect![[r#"
            7:19-7:27 warning [uninitialized-property] $byCount is typed and nothing initialises it: reading it before a write is an Error. Give it a default or assign it in the constructor
            10:19-10:25 warning [uninitialized-property] $eager is typed and nothing initialises it: reading it before a write is an Error. Give it a default or assign it in the constructor
        "#]],
    );
}

#[test]
fn asking_about_another_class_s_property_does_not_make_this_one_lazy() {
    // `isset($other->cache)` is about a property of something else; the class's own `$cache` is
    // still never written.
    check_asked_for_with(
        r#"
//- /src/app.php
<?php
namespace App;

final class Holder
{
    private array $cache;

    public function has(self $other): bool
    {
        return isset($other->cache);
    }
}
"#,
        &["uninitialized-property"],
        |_| {},
        expect![[r#"
            6:19-6:25 warning [uninitialized-property] $cache is typed and nothing initialises it: reading it before a write is an Error. Give it a default or assign it in the constructor
        "#]],
    );
}

#[test]
fn a_public_property_the_file_writes_from_outside_is_filled_by_whoever_made_the_object() {
    // The test double at the bottom of a test file, whose test fills its public slot. `$hidden` is
    // the control: written the same way from outside, but private, so the write cannot be what
    // initialises it -- PHP would refuse it.
    check_asked_for_with(
        r#"
//- /tests/app.php
<?php
namespace App;

final class DeliveryTest
{
    public function testSends(): void
    {
        $manager = new TestableManager();
        $manager->connection = new \stdClass();
        $manager->hidden = new \stdClass();
    }
}

final class TestableManager
{
    public \stdClass $connection;
    private \stdClass $hidden;
}
"#,
        &["uninitialized-property"],
        |_| {},
        expect![[r#"
            9:36-9:45 error [undefined-type] Undefined type stdClass
            10:19-10:25 error [inaccessible-member] Cannot access private property App\TestableManager::$hidden
            10:32-10:41 error [undefined-type] Undefined type stdClass
            16:12-16:21 error [undefined-type] Undefined type stdClass
            17:13-17:22 error [undefined-type] Undefined type stdClass
            17:23-17:30 warning [uninitialized-property] $hidden is typed and nothing initialises it: reading it before a write is an Error. Give it a default or assign it in the constructor
        "#]],
    );
}

#[test]
fn a_property_an_orm_fills_is_not_reported() {
    // `#[Column]` is named as an attribute an ORM fills the property through; `$note` carries an
    // attribute nobody named and stays reported.
    check_asked_for_with(
        r#"
//- /src/app.php
<?php
namespace App;

use Orm\Mapping as ORM;

#[\Attribute]
final class Note {}

final class Offer
{
    #[ORM\Id]
    #[ORM\Column(type: 'integer')]
    private int $id;

    #[ORM\Column]
    public string $state;

    #[Note]
    public string $note;
}
"#,
        &["uninitialized-property"],
        |world| world.set_filling_attributes(&["Orm\\Mapping\\Column", "Orm\\Mapping\\Id"]),
        expect![[r#"
            4:5-4:16 error [undefined-type] Undefined type Orm\Mapping
            6:3-6:13 error [undefined-type] Undefined type Attribute
            11:7-11:13 error [undefined-type] Undefined type ORM\Id
            12:7-12:17 error [undefined-type] Undefined type ORM\Column
            15:7-15:17 error [undefined-type] Undefined type ORM\Column
            19:19-19:24 warning [uninitialized-property] $note is typed and nothing initialises it: reading it before a write is an Error. Give it a default or assign it in the constructor
        "#]],
    );
}
