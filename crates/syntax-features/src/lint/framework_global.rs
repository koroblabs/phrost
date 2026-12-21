//! `no-global` and the globals a framework owns.
//!
//! The rule is right about a project's own globals: state that reaches a function from nowhere its
//! signature says. It is not right about a global the *framework* sets on every request and reads
//! itself, because there is then no other way to read it -- Drupal's kernel fills `$base_url`,
//! `$base_path` and three more in `initializeRequestGlobals()`, and core reads them with `global`
//! in 37 files outside its tests. A project's logger replacing core's syslog logger writes the
//! same `global $base_url;` core's does, and a test of a mail formatter sets
//! `$GLOBALS['base_url']` first, as core's own tests do. Nine of nine findings on one real Drupal
//! project were these.
//!
//! So the names come from the framework, through the selection, and this crate names none of
//! them. A `global` statement is left alone only when every variable it brings in is one; a
//! `$GLOBALS` access only when its key is a string naming one. A bare `$GLOBALS`, a computed key,
//! or a `global` that mixes in a project's own name stay reported.

use mago_span::{HasSpan, Span};
use mago_syntax::cst::{Expression, Literal, Node, Program, Variable};

use super::descent::Descent;

pub(super) struct FrameworkGlobal;

impl FrameworkGlobal {
    /// Whether the finding at `span` -- the `global` keyword, or the `$GLOBALS` variable -- reads
    /// only globals in `owned`.
    pub(super) fn is_at(program: &Program<'_>, span: Span, owned: &[&str]) -> bool {
        if owned.is_empty() {
            return false;
        }
        Descent::to(program, span, |node| match node {
            Node::Global(global) if global.global.span == span => Some(
                global
                    .variables
                    .iter()
                    .all(|variable| Self::names_one(variable, owned)),
            ),
            // Above the variable, so the access is met first on the way down.
            Node::ArrayAccess(access) if access.array.span() == span => {
                Some(Self::keys_one(access.index, owned))
            }
            Node::DirectVariable(variable) if variable.span == span => Some(false),
            _ => None,
        })
        .unwrap_or(false)
    }

    fn names_one(variable: &Variable<'_>, owned: &[&str]) -> bool {
        match variable {
            Variable::Direct(direct) => direct
                .name
                .strip_prefix(b"$")
                .and_then(|name| std::str::from_utf8(name).ok())
                .is_some_and(|name| owned.contains(&name)),
            Variable::Indirect(_) | Variable::Nested(_) => false,
        }
    }

    fn keys_one(index: &Expression<'_>, owned: &[&str]) -> bool {
        match index {
            Expression::Literal(Literal::String(key)) => key
                .value
                .and_then(|value| std::str::from_utf8(value).ok())
                .is_some_and(|name| owned.contains(&name)),
            _ => false,
        }
    }
}
