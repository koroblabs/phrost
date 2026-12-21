//! Where the `use` line for a class goes: in its place where the file keeps them sorted, after the
//! last one where it does not.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;
use phrost_view::{ImportEdit, ImportKind, IndexView};

const CLASSES: &str = r#"
//- /src/Awning.php
<?php
namespace Awnings;
class Awning {}

//- /src/Lamp.php
<?php
namespace Shop\Light;
class Lamp {}

//- /src/Shade.php
<?php
namespace Shop\Light;
class Shade {}

//- /src/Zebra.php
<?php
namespace Zoo;
class Zebra {}
"#;

/// The head of a file with `imports` in it, after each of `classes` is imported into it at once.
fn check(imports: &str, classes: &[&str], expect: Expect) {
    let spec = FixtureSpec::parse(&format!(
        "{CLASSES}\n//- /src/Window.php\n<?php\nnamespace App;\n{imports}\nclass Window {{@at@}}\n"
    ));
    let world = World::build(&spec);
    let position = spec.markers().position("at");
    let file = world.file_id(&position.path);

    let text = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let edits =
            ImportEdit::joined(classes.iter().filter_map(|class| {
                view.import_for(position.offset, class, ImportKind::ClassLike)
            }));
        let mut text = world.text_of(file).to_owned();
        for edit in edits.iter().rev() {
            text.insert_str(usize::from(edit.at), &edit.text);
        }
        text
    });
    spec.markers().assert_all_used();
    expect.assert_eq(&text);
}

#[test]
fn sorted_imports_stay_sorted() {
    let imports = "\nuse Shop\\Door;\nuse Shop\\LightRow;\nuse Vendor\\Tool;\n";
    check(
        imports,
        &["Zoo\\Zebra", "Awnings\\Awning", "Shop\\Light\\Lamp"],
        expect![[r#"
            <?php
            namespace App;

            use Awnings\Awning;
            use Shop\Door;
            use Shop\Light\Lamp;
            use Shop\LightRow;
            use Vendor\Tool;
            use Zoo\Zebra;

            class Window {}
        "#]],
    );
}

/// Both belong between the same two lines, and in one order whatever order they were asked in.
#[test]
fn two_for_one_place_are_one_edit_in_order() {
    check(
        "\nuse Shop\\Door;\nuse Vendor\\Tool;\n",
        &["Shop\\Light\\Shade", "Shop\\Light\\Lamp"],
        expect![[r#"
            <?php
            namespace App;

            use Shop\Door;
            use Shop\Light\Lamp;
            use Shop\Light\Shade;
            use Vendor\Tool;

            class Window {}
        "#]],
    );
}

#[test]
fn unsorted_imports_get_it_after_the_last() {
    check(
        "\nuse Vendor\\Tool;\nuse Shop\\Door;\n",
        &["Awnings\\Awning"],
        expect![[r#"
            <?php
            namespace App;

            use Vendor\Tool;
            use Shop\Door;
            use Awnings\Awning;

            class Window {}
        "#]],
    );
}

/// The grouped line is one line, by the first name in it, and a `use function` is no part of the
/// order.
#[test]
fn a_group_and_a_function_are_stepped_around() {
    check(
        "\nuse Shop\\{Door, Aisle};\nuse Vendor\\Tool;\n\nuse function Alpha\\run;\n",
        &["Awnings\\Awning", "Shop\\Light\\Lamp"],
        expect![[r#"
            <?php
            namespace App;

            use Awnings\Awning;
            use Shop\{Door, Aisle};
            use Shop\Light\Lamp;
            use Vendor\Tool;

            use function Alpha\run;

            class Window {}
        "#]],
    );
}
