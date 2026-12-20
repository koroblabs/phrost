//! A class whose docblock lists who may extend it, and what an `instanceof` guard leaves of it.
//!
//! `@phpstan-sealed A|B` and Psalm's `@psalm-inheritors A|B` say the listed classes are the whole
//! of what a value of the class can be. So a guard that rules `A` out leaves `B`, the reading both
//! tools give it -- and a class extending it without being listed breaks that claim, which both
//! report. The list is written as a union, and a union of three lowers nested; every class in it
//! counts.

use expect_test::expect;

use super::{Query, check, diagnostics};

const FIXTURE: &str = r#"
//- /src/Shapes.php
<?php
namespace App;

/** @psalm-inheritors Socket|Pipe */
interface Channel {}
final class Socket implements Channel { public int $port = 0; }
final class Pipe implements Channel { public string $path = ''; }

/**
 * @phpstan-sealed Disc|Tile|Mesh
 */
abstract class Figure {}
final class Disc extends Figure { public float $radius = 1.0; }
final class Tile extends Figure { public float $edge = 1.0; }
class Mesh extends Figure { public int $faces = 4; }
final class Cube extends Mesh {}

//- /src/Reader.php
<?php
namespace App;

final class Reader
{
    public function channel(Channel $c): string
    {
        if ($c instanceof Socket) { return (string) $c->port; }
        return $c->pa@pipe@th;
    }

    public function maybe(?Channel $c): void
    {
        if ($c instanceof Socket) { return; }
        $c@maybe@;
    }

    public function figure(Figure $f): int
    {
        if ($f instanceof Disc) { return 1; }
        if ($f instanceof Tile) { return 2; }
        return $f->fa@mesh@ces;
    }

    public function unrelated(Channel $c): void
    {
        if ($c instanceof \Countable) { return; }
        $c@open@;
    }
}
"#;

#[test]
fn a_guard_ruling_out_listed_classes_leaves_the_rest() {
    check(
        FIXTURE,
        &[
            Query::hover("one of two ruled out", "pipe"),
            Query::hover("a nullable one keeps its null", "maybe"),
            Query::hover("two of three ruled out", "mesh"),
            Query::hover("a class off the list rules nothing out", "open"),
        ],
        expect![[r#"
            one of two ruled out
            - code: <?php
            namespace App;

            class Pipe
            {
                public string $path
            }
            a nullable one keeps its null
            - code: ?Pipe $c
            - note: narrowed by a guard
            two of three ruled out
            - code: <?php
            namespace App;

            class Mesh
            {
                public int $faces
            }
            a class off the list rules nothing out
            - code: Channel $c
            - note: narrowed by a guard
        "#]],
    );
}

#[test]
fn a_class_extending_a_sealed_one_off_its_list_is_reported() {
    diagnostics::check(
        r#"
//- /src/Shapes.php
<?php
namespace App;

/** @psalm-inheritors Socket|Pipe */
interface Channel {}
final class Socket implements Channel {}
final class Pipe implements Channel {}

/** @phpstan-sealed Disc|Tile|Mesh */
abstract class Figure {}
final class Disc extends Figure {}
final class Tile extends Figure {}
class Mesh extends Figure {}

//- /src/More.php
<?php
namespace App;

final class Cube extends Mesh {}
final class Wedge extends Figure {}
interface Sized {}
final class Queue implements Channel, Sized {}
interface Duplex extends Channel {}
"#,
        expect![[r#"
            5:13-5:18 warning [unlisted-inheritor] App\Wedge is not among the classes App\Figure allows to extend it
            7:13-7:18 warning [unlisted-inheritor] App\Queue is not among the classes App\Channel allows to extend it
        "#]],
    );
}
