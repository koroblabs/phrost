//! A rename asked inside a PHP 8.4 property hook's body.
//!
//! A hook is a function in all but name -- `set(Item $value) { ... }` binds a parameter and may
//! write locals -- so a rename there is about names scoped to the hook, and a member reached from
//! one is the member everywhere. The roadmap recorded this as unchecked; these pin it.

use std::fmt::Write as _;

use expect_test::{Expect, expect};
use phrost_harness::{OpenScope, World};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

use crate::{references_in, rename_target};

/// Every range a rename from each marked cursor edits, in the fixture's one file.
fn check(fixture: &str, markers: &[&str], expect: Expect) {
    let spec = FixtureSpec::parse(fixture);
    let world = World::build(&spec);
    let mut out = String::new();
    for marker in markers {
        let position = spec.markers().position(marker);
        let cursor = world.file_id(&position.path);
        let open = world.open(OpenScope::EveryFile, Some(cursor));
        let view = IndexView::in_file(world.skeleton(), &open, cursor);
        let _ = write!(out, "@{marker}:");
        match rename_target(&view, position.offset) {
            None => out.push_str(" nothing to rename"),
            Some(target) => {
                for range in references_in(&view, &target) {
                    let _ = write!(out, " {}", world.render_range(cursor, range));
                }
            }
        }
        out.push('\n');
    }
    spec.markers().assert_all_used();
    expect.assert_eq(&out);
}

#[test]
fn a_hooks_parameter_its_locals_and_the_members_it_reaches_rename_as_they_would_anywhere() {
    check(
        r#"
//- /src/Basket.php
<?php
namespace App;

final class Basket
{
    private int $count = 0;

    public string $label {
        set(string $va@param@lue) {
            $trim@local@med = trim($value);
            $this->co@member@unt = strlen($trimmed);
            $this->label = $trimmed;
        }
        get => $this->label . $this->count;
    }

    public function size(): int
    {
        $value = $this->count;
        return $value;
    }
}
"#,
        &["param", "local", "member"],
        expect![[r#"
            @param: 9:20-9:26 10:29-10:35
            @local: 10:13-10:21 11:35-11:43 12:28-12:36
            @member: 6:17-6:23 11:20-11:25 14:38-14:43 19:25-19:30
        "#]],
    );
}
