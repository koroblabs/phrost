//! A `@var` on a local over a value only a docblock describes.
//!
//! The tag is how code corrects a comment somebody else wrote. A library documents a string
//! property `@var array`, and `/** @var string $uri */ $uri = $this->uri;` is how a subclass says
//! what it really holds. Nothing at runtime checks either claim, so the annotation is not wrong
//! because the other comment disagrees. Over a *native* declaration the runtime has already settled
//! it, and the annotation that contradicts that is still reported. PHPStan draws the line in the
//! same place: it judges an annotation against the native type alone.

use std::fmt::Write as _;

use expect_test::expect;
use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;

use crate::{IndexView, assignments::AssignedTo};

#[test]
fn an_annotation_contradicts_a_native_type_and_not_a_comment() {
    let fixture = r#"
//- /src/Base.php
<?php
class Base
{
    /** @var array */
    protected $address;

    protected array $pieces = [];

    /** @return array */
    protected function label() { return 'x'; }
}
//- /src/Child.php
<?php
class Child extends Base
{
    public function read(): void
    {
        /** @var string $address */
        $address = $this->address;
        /** @var string $label */
        $label = $this->label();
        /** @var string $pieces */
        $pieces = $this->pieces;
    }
}
"#;
    let spec = FixtureSpec::parse(fixture);
    let world = World::build(&spec);
    let file = world.file_id("src/Child.php");
    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let mut out = String::new();
        for found in view.incompatible_assignments() {
            let AssignedTo::Annotated(name) = &found.target else {
                continue;
            };
            let _ = writeln!(
                out,
                "{} ${name} takes {}, and this is {}",
                world.render_range(file, found.range),
                found.declared,
                found.given
            );
        }
        out
    });
    expect![[r#"
        11:19-11:32 $pieces takes string, and this is array
    "#]]
    .assert_eq(&rendered);
}
