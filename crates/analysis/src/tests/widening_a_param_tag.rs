//! A `@param` narrower than what its callers pass, widened where only the tag refuses the value.

use std::fmt::Write as _;

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

use super::actions::check;

/// The widening offers at the marker, with the other files' text supplied the way the server
/// supplies it, each shown as the line it leaves in the file it edits.
fn check_across(fixture: &str, marker: &str, expect: Expect) {
    let spec = FixtureSpec::parse(fixture);
    let world = World::build(&spec);
    let position = spec.markers().position(marker);
    let file = world.file_id(&position.path);
    let read = |other| Some(std::sync::Arc::<str>::from(world.text_of(other)));

    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let request = crate::ActionRequest {
            view: &view,
            at: phrost_model::TextRange::empty(position.offset),
            only: &[crate::ActionKind::QuickFix],
            asked: Default::default(),
            other_files: Some(crate::OtherFiles(&read)),
        };
        let mut out = String::new();
        for action in crate::code_actions(&request) {
            if !action.title.starts_with("Let @param") {
                continue;
            }
            let _ = writeln!(out, "- {}", action.title);
            let edits = action.edits.iter().map(|edit| (file, edit)).chain(
                action
                    .elsewhere
                    .iter()
                    .flat_map(|other| other.edits.iter().map(move |edit| (other.file, edit))),
            );
            for (target, edit) in edits {
                let text = world.text_of(target);
                let (start, end) = (
                    usize::from(edit.range.start()),
                    usize::from(edit.range.end()),
                );
                let applied = format!("{}{}{}", &text[..start], edit.text, &text[end..]);
                let at = applied[..start].rfind('\n').map_or(0, |at| at + 1);
                let to = applied[at..].find('\n').map_or(applied.len(), |to| at + to);
                let _ = writeln!(
                    out,
                    "    in {} leaves `{}`",
                    world.path_of(target),
                    applied[at..to].trim()
                );
            }
        }
        if out.is_empty() {
            out.push_str("- (nothing on offer)\n");
        }
        out
    });
    spec.markers().assert_all_used();
    expect.assert_eq(&rendered);
}

#[test]
fn a_callee_in_another_file_has_its_tag_widened_there() {
    check_across(
        r#"
//- /src/Picker.php
<?php
namespace App;

final class Picker
{
    /**
     * @param array<string, string> $choices
     */
    public function pick(array $choices): string
    {
        return (string) reset($choices);
    }
}

//- /src/Page.php
<?php
namespace App;

final class Page
{
    public const STEPS = ['3' => 'Three', '9' => 'Nine'];

    public function render(Picker $picker): string
    {
        return $picker->pick(self::ST@here@EPS);
    }
}
"#,
        "here",
        expect![[r#"
            - Let @param $choices take array<int|string, string>
                in src/Picker.php leaves `* @param array<int|string, string> $choices`
        "#]],
    );
}

#[test]
fn a_callee_in_a_dependency_is_left_alone() {
    const FIXTURE: &str = r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src/"}}}

//- /vendor/acme/menus/src/Picker.php
<?php
namespace Acme\Menus;

final class Picker
{
    /**
     * @param array<string, string> $choices
     */
    public function pick(array $choices): string
    {
        return (string) reset($choices);
    }
}

//- /src/Page.php
<?php
namespace App;

use Acme\Menus\Picker;

final class Page
{
    public const STEPS = ['3' => 'Three', '9' => 'Nine'];

    public function render(Picker $picker): string
    {
        return $picker->pick(self::ST@here@EPS);
    }
}
"#;
    // The finding is there, so the empty menu below is the refusal and not a silence.
    super::diagnostics::check(
        FIXTURE.replace("@here@", "").as_str(),
        expect![[r#"
        12:30-12:41 error [incompatible-argument] $choices takes array<string, string>, and this is array<int, string>
    "#]],
    );
    check_across(
        FIXTURE,
        "here",
        expect![[r#"
            - (nothing on offer)
        "#]],
    );
}

#[test]
fn an_int_keyed_array_widens_the_key_of_a_string_keyed_tag() {
    check(
        r#"
//- /src/Menu.php
<?php
namespace App;

final class Menu
{
    public const SIZES = [
        'cup' => ['small' => 'Small', 'large' => 'Large'],
        'box' => ['6' => 'Six', '12' => 'Twelve'],
    ];

    /**
     * @param array<string, string> $choices
     *   The choices, by key.
     */
    private function labelFor(array $choices, string $key): string
    {
        return $choices[$key] ?? '';
    }

    public function show(string $kind, string $key): string
    {
        return $this->labelFor(self::SI@here@ZES[$kind] ?? [], $key);
    }
}
"#,
        "here",
        expect![[r#"
            - Let @param $choices take array<int|string, string>
                leaves `* @param array<int|string, string> $choices`
        "#]],
    );
}

#[test]
fn nothing_is_offered_where_the_hint_refuses_the_value_too() {
    check(
        r#"
//- /src/Clock.php
<?php
namespace App;

final class Tick {}

final class Clock
{
    /**
     * @param non-empty-string $label
     */
    private function stamp(string $label): string
    {
        return $label;
    }

    public function run(?Tick $tick): string
    {
        return $this->stamp(new T@here@ick());
    }
}
"#,
        "here",
        expect![[r#"
            - Extract $tick2
                leaves `return $this->stamp(new Tick());`
                leaves `return $this->stamp($tick2);`
        "#]],
    );
}

#[test]
fn an_untyped_parameter_widens_its_tag_by_a_union() {
    check(
        r#"
//- /src/Shelf.php
<?php
namespace App;

final class Label {}

final class Shelf
{
    /**
     * @param ?string $code
     */
    private function find($code): string
    {
        return (string) $code;
    }

    public function run(Label|string $code): string
    {
        return $this->find($c@here@ode);
    }
}
"#,
        "here",
        expect![[r#"
            - Extract $find
                leaves `return $this->find($code);`
                leaves `return $find;`
            - Let @param $code take string|Label|null
                leaves `* @param string|Label|null $code`
        "#]],
    );
}
