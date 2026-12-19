//! What a documented parameter holds when its default is `null`, and when a `@global` beside it
//! names it too.
//!
//! `@param string $ignore_class` over `$ignore_class = null` is WordPress's commonest spelling of an
//! optional argument: the default is a null the parameter holds, whatever the docblock says, and
//! PHPStan adds it the same way. And a `@global` naming a parameter is about the global of that
//! name, which the body never reaches without a `global` statement -- WordPress documents
//! `notice( $post = null )` with both `@global WP_Post $post` and `@param WP_Post|null $post`, and
//! the global used to win.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_default_of_null_is_a_null_and_a_global_does_not_replace_a_parameter() {
    check_view(
        r#"
//- /src/a.php
<?php
class Post {}
class Db {}

/**
 * @param string $ignore Optional.
 * @param string $named
 * @param ?string $said
 */
function optional($ignore = null, $named = 'x', $said = null): void
{
    $ign@ignore@ore;
    $nam@named@ed;
    $sa@said@id;
}

/**
 * @global Post $post Global post object.
 * @global Db $db
 *
 * @param Post|null $post The currently edited post.
 */
function notice($post = null): void
{
    global $db;
    $po@post@st;
    $d@db@b;
}
"#,
        &[
            Query::variable_type("a documented string defaulting to null", "ignore"),
            Query::variable_type("one defaulting to a string", "named"),
            Query::variable_type("one that already said null", "said"),
            Query::variable_type("a parameter a @global also names", "post"),
            Query::variable_type("a global the body declares", "db"),
        ],
        expect![[r#"
            a documented string defaulting to null
            - ?string
            one defaulting to a string
            - string
            one that already said null
            - ?string
            a parameter a @global also names
            - ?Post
            a global the body declares
            - Db
        "#]],
    );
}
