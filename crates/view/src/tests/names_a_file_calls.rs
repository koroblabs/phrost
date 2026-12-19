//! Two rules that order a name-completion page beyond the project-first split -- see
//! [`crate::candidates`].
//!
//! A function the file already calls comes before everything the walk finds, as an import does: a
//! one-letter prefix is held by more than a page of names on any real project, and `m|` in a file
//! calling `min()` offered two hundred others and not `min`. And a name that begins in the case the
//! prefix was typed in comes before one that does not, project or not: a lowercase letter is how
//! PHP spells a function, so `ra|` asks for `range` before the project's `Ratio`.
//!
//! Called directly rather than through [`super::Query`], for the reason `candidates` gives: the
//! property is about `limit`.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;

use crate::{IndexView, NameKinds};

/// A dependency's functions under one letter, the project's classes under the same letter, and a
/// file that calls one of the functions further down.
const PROJECT: &str = r#"
//- /vendor/acme/src/functions.php
<?php
function raffle(): void {}
function rally(): void {}
function ramble(): void {}
function rampart(): void {}

//- /src/Ratio.php
<?php
namespace App;

class Ratio {}

class Rafter {}

class Rampart {}

//- /src/Report.php
<?php
namespace App;

class Report
{
    public function run(): void
    {
        @here@
        rampart();
    }
}
"#;

fn check(prefix: &str, limit: usize, expect: Expect) {
    let spec = FixtureSpec::parse(PROJECT);
    let world = World::build(&spec);
    let file = world.file_id("src/Report.php");
    let offset = spec.markers().position("here").offset;

    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        view.candidates_with_prefix(offset, prefix, NameKinds::Any, limit)
            .iter()
            .map(|candidate| format!("{:?} {}\n", candidate.kind, candidate.fqn))
            .collect::<String>()
    });
    spec.markers().assert_all_used();
    expect.assert_eq(&rendered);
}

/// The called function first, then what begins in lowercase, then the project's capitals.
#[test]
fn a_lowercase_prefix_offers_what_the_file_calls_then_functions_then_classes() {
    check(
        "ra",
        200,
        expect![[r#"
        Function rampart
        Function raffle
        Function rally
        Function ramble
        Class App\Rafter
        Class App\Rampart
        Class App\Ratio
    "#]],
    );
}

/// A capital asks for a class, and the project's own lead as they always did.
#[test]
fn a_capital_prefix_offers_the_projects_classes_first() {
    check(
        "Ra",
        200,
        expect![[r#"
        Function rampart
        Class App\Rafter
        Class App\Rampart
        Class App\Ratio
        Function raffle
        Function rally
        Function ramble
    "#]],
    );
}

/// Cut at two rows, the called function still makes the page.
#[test]
fn a_called_function_survives_a_page_cut_short() {
    check(
        "r",
        2,
        expect![[r#"
        Function rampart
        Function raffle
    "#]],
    );
}
