//! An option of PHP's own `php.ini`, named by the string `ini_get` and `ini_set` are given.
//!
//! The names are the engine's and no file declares them, so they come from the language's own
//! contracts: offered inside the quotes, described on hover by where the option may be changed, and
//! a misspelling reported as the near miss it is -- `ini_get('memroy_limit')` returns `false`, and
//! nothing else would ever say so.

use expect_test::expect;

use super::{Query, check_with, diagnostics::check_framework};

const FIXTURE: &str = r#"
//- /stubs.php
<?php
function ini_get(string $option): string|false {}
function ini_set(string $option, string|int|float|bool|null $value): string|false {}

//- /src/Tuning.php
<?php
namespace App;

final class Tuning
{
    public function raise(): void
    {
        ini_set('max_exec@offered@', '120');
        echo ini_get('memory@here@_limit');
        echo ini_get('max_input@fixed@_vars');
        echo ini_get('xdebug.mode');
        echo ini_get('memroy_limit');
    }
}
"#;

fn language(world: &mut phrost_harness::World) {
    world.contracts_mut().install_language_contracts();
}

#[test]
fn an_option_is_offered_and_described_by_where_it_can_be_changed() {
    check_with(
        FIXTURE,
        &[
            Query::completion("the options a prefix narrows to", "offered"),
            Query::hover("an option ini_set can change", "here"),
            Query::hover("one only a configuration file can", "fixed"),
        ],
        language,
        expect![[r#"
            the options a prefix narrows to
            - max_execution_time [catalog key]  core: ini_set can change it
            - ... and the client must ask again
            - accepting the first leaves `ini_set('max_execution_time', '120');`
            an option ini_set can change
            - code: 'memory_limit'
            - note: core: ini_set can change it
            one only a configuration file can
            - code: 'max_input_vars'
            - note: core: set in php.ini, .htaccess or .user.ini, not by ini_set
        "#]],
    );
}

/// The misspelling only. An extension's own option -- `xdebug.mode` -- is absent from the list and
/// near nothing in it, which is what an option the list cannot know looks like.
#[test]
fn a_misspelt_option_reports_and_an_unknown_extension_s_does_not() {
    check_framework(
        FIXTURE,
        language,
        expect![[r#"
            12:22-12:36 warning [unknown-catalog-key] No ini option is registered as `memroy_limit`. Did you mean `memory_limit`?
        "#]],
    );
}
