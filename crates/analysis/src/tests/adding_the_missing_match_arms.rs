//! The arms a `match` over an enum leaves out, written into it.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

/// The file at the marker with the fix applied, whole.
fn check(fixture: &str, expect: Expect) {
    let spec = FixtureSpec::parse(fixture);
    let world = World::build(&spec);
    let position = spec.markers().position("at");
    let file = world.file_id(&position.path);

    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let request = crate::ActionRequest {
            view: &view,
            at: phrost_model::TextRange::empty(position.offset),
            only: &[crate::ActionKind::QuickFix],
            asked: Default::default(),
            other_files: None,
            deliberate: None,
        };
        let Some(action) = crate::code_actions(&request)
            .into_iter()
            .find(|action| action.title == "Add the missing arms")
        else {
            return "(nothing offered)\n".to_owned();
        };

        let mut text = world.text_of(file).to_owned();
        let mut edits = action.edits.clone();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start()));
        for edit in edits {
            let range = usize::from(edit.range.start())..usize::from(edit.range.end());
            text.replace_range(range, &edit.text);
        }
        text
    });

    spec.markers().assert_all_used();
    expect.assert_eq(&rendered);
}

#[test]
fn each_case_left_out_gets_an_arm_after_the_last_one() {
    check(
        r#"
//- /src/Suit.php
<?php
namespace App;

enum Suit
{
    case Hearts;
    case Spades;
    case Clubs;

    public function colour(): string
    {
        return match ($th@at@is) {
            self::Spades => 'black',
        };
    }
}
"#,
        expect![[r#"
            <?php
            namespace App;

            enum Suit
            {
                case Hearts;
                case Spades;
                case Clubs;

                public function colour(): string
                {
                    return match ($this) {
                        self::Spades => 'black',
                        self::Hearts => throw new \LogicException('Suit::Hearts is not handled.'),
                        self::Clubs => throw new \LogicException('Suit::Clubs is not handled.'),
                    };
                }
            }
        "#]],
    );
}

#[test]
fn the_enum_is_spelled_as_the_arms_spell_it_and_a_comma_is_added() {
    check(
        r#"
//- /src/Suit.php
<?php
namespace App\Cards;

enum Suit
{
    case Hearts;
    case Spades;
}

//- /src/Deck.php
<?php
namespace App;

use App\Cards\Suit as Colour;

function score(Colour $suit): int
{
    return match ($suit) {
        Colour::Hearts => 1 // the red one
    }@at@;
}
"#,
        expect![[r#"
            <?php
            namespace App;

            use App\Cards\Suit as Colour;

            function score(Colour $suit): int
            {
                return match ($suit) {
                    Colour::Hearts => 1, // the red one
                    Colour::Spades => throw new \LogicException('Suit::Spades is not handled.'),
                };
            }
        "#]],
    );
}

#[test]
fn a_match_on_one_line_stays_on_it() {
    check(
        r#"
//- /src/Deck.php
<?php
namespace App;

enum Suit
{
    case Hearts;
    case Spades;
    case Clubs;
}

function score(Suit $suit): int
{
    return ma@at@tch ($suit) { Suit::Hearts => 1 };
}
"#,
        expect![[r#"
            <?php
            namespace App;

            enum Suit
            {
                case Hearts;
                case Spades;
                case Clubs;
            }

            function score(Suit $suit): int
            {
                return match ($suit) { Suit::Hearts => 1, Suit::Spades => throw new \LogicException('Suit::Spades is not handled.'), Suit::Clubs => throw new \LogicException('Suit::Clubs is not handled.') };
            }
        "#]],
    );
}

#[test]
fn a_trailing_comma_on_one_line_is_not_doubled() {
    check(
        r#"
//- /src/Deck.php
<?php
namespace App;

enum Suit
{
    case Hearts;
    case Spades;
}

function score(Suit $suit): int
{
    return match ($suit) { Suit::Hearts => 1@at@, };
}
"#,
        expect![[r#"
            <?php
            namespace App;

            enum Suit
            {
                case Hearts;
                case Spades;
            }

            function score(Suit $suit): int
            {
                return match ($suit) { Suit::Hearts => 1, Suit::Spades => throw new \LogicException('Suit::Spades is not handled.') };
            }
        "#]],
    );
}

#[test]
fn an_enum_no_arm_names_is_imported() {
    check(
        r#"
//- /src/Cards/Suit.php
<?php
namespace App\Cards;

enum Suit
{
    case Hearts;
    case Spades;
}

//- /src/Cards/Trump.php
<?php
namespace App\Cards;

final class Trump
{
    public const HEARTS = Suit::Hearts;
}

//- /src/Deck.php
<?php
namespace App;

use App\Cards\Trump;

function score(\App\Cards\Suit $suit): int
{
    return match ($su@at@it) {
        Trump::HEARTS => 1,
    };
}
"#,
        expect![[r#"
            <?php
            namespace App;

            use App\Cards\Suit;
            use App\Cards\Trump;

            function score(\App\Cards\Suit $suit): int
            {
                return match ($suit) {
                    Trump::HEARTS => 1,
                    Suit::Hearts => throw new \LogicException('Suit::Hearts is not handled.'),
                    Suit::Spades => throw new \LogicException('Suit::Spades is not handled.'),
                };
            }
        "#]],
    );
}

#[test]
fn a_cursor_in_a_match_written_inside_an_arm_is_not_about_the_outer_one() {
    check(
        r#"
//- /src/Deck.php
<?php
namespace App;

enum Suit
{
    case Hearts;
    case Spades;
}

function score(Suit $suit, int $n): int
{
    return match ($suit) {
        Suit::Hearts => match ($n) {
            1 => 2@at@,
            default => 3,
        },
    };
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}
