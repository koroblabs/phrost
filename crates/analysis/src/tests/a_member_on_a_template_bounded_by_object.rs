//! A template bounded by `object` and declared in another file is `object` where it is read.
//!
//! `member-on-object` stays quiet on a class nobody declares, and a template is a name that is no
//! class -- so the question is whether a template from somewhere else ever arrives as its bare name,
//! where the file reading it has no `@template` to recognise it by. It does not: every way of
//! reaching one -- through `@extends`, through a subclass that supplies nothing, a trait, an
//! interface, a property and a return -- arrives as its bound, and is reported as `object` is.

use expect_test::expect;

use super::diagnostics::check_asked_for;

const FIXTURE: &str = r#"
//- /src/Box.php
<?php
namespace App;

/**
 * @template U of object
 */
class Box
{
    /** @var U */
    public object $item;

    /** @return U */
    public function get(): object { return $this->item; }
}

//- /src/Holds.php
<?php
namespace App;

/** @template W of object */
trait Holds
{
    /** @var W */
    public object $held;

    /** @return W */
    public function held(): object { return $this->held; }
}

//- /src/Source.php
<?php
namespace App;

/** @template V of object */
interface Source
{
    /** @return V */
    public function read(): object;
}

//- /src/use.php
<?php
namespace App;

/** @extends Box<object> */
final class Typed extends Box {}

final class Raw extends Box
{
    public function own(): void { $this->item->raw(); }
}

final class UsesTrait
{
    use Holds;
}

/** @param Box<object> $typed */
function reads(Box $box, Box $typed, Typed $sub, Source $source, UsesTrait $trait): void
{
    $box->get()->bare();
    $box->item->bareProperty();
    $typed->get()->typed();
    $sub->get()->extended();
    $source->read()->fromInterface();
    $trait->held()->fromTrait();
    $trait->held->traitProperty();
}
"#;

#[test]
fn a_template_from_another_file_arrives_as_its_bound() {
    check_asked_for(
        FIXTURE,
        &["member-on-object"],
        expect![[r#"
        9:48-9:51 warning [member-on-object] Nothing declares raw() on object, which names no class
        20:18-20:22 warning [member-on-object] Nothing declares bare() on object, which names no class
        21:17-21:29 warning [member-on-object] Nothing declares bareProperty() on object, which names no class
        22:20-22:25 warning [member-on-object] Nothing declares typed() on object, which names no class
        23:18-23:26 warning [member-on-object] Nothing declares extended() on object, which names no class
        24:22-24:35 warning [member-on-object] Nothing declares fromInterface() on object, which names no class
        25:21-25:30 warning [member-on-object] Nothing declares fromTrait() on object, which names no class
        26:19-26:32 warning [member-on-object] Nothing declares traitProperty() on object, which names no class
    "#]],
    );
}
