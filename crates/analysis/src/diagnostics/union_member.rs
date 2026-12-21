//! A member one class of a union receiver declares and another does not.
//!
//! `function greet(User|Guest $visitor) { return $visitor->name(); }` resolves -- `User` writes
//! `name()`, so goto lands and `undefined-method` has nothing to say -- and fails at runtime on every
//! call that hands it a `Guest`. PHPStan reports it from level 7 (`checkUnionTypes`).
//!
//! Asked for rather than always on, the way `member-on-object` is: a union of classes is often a
//! value an earlier line already told apart in a way nothing here reads -- a `match` on a `type`
//! field, a `getKind()` -- and a project that wants the level-7 reading switches it on. Only an
//! operand the index can account for whole speaks: one with `__call`/`__get`, an unindexed parent,
//! or no declaration at all is a class that may well answer.

use phrost_view::{IndexView, MemberKind};

use super::{Check, Diagnostic, Severity};

pub(crate) const MEMBER_ON_PART_OF_UNION: &str = "member-on-part-of-union";

pub(super) struct MemberOnPartOfUnion;

impl Check for MemberOnPartOfUnion {
    fn asked_for(&self) -> Option<&'static str> {
        Some(MEMBER_ON_PART_OF_UNION)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for access in view.member_accesses().iter() {
            let Some(class) = &access.missing_on else {
                continue;
            };
            if view.member_existence_checked(access.range.start(), access.name.as_str()) {
                continue;
            }
            let class = phrost_view::display_class_name(class.as_str());
            let name = access.name.as_str();
            let message = match access.kind {
                MemberKind::Method => {
                    format!("{class} has no method {name}(), and may be what arrives here")
                }
                _ => format!("{class} has no property ${name}, and may be what arrives here"),
            };
            out.push(Diagnostic {
                range: access.range,
                // A warning: the class that lacks it may never be what arrives, which is a fact
                // about the callers -- PHP fails only on the runs where it is.
                severity: Severity::Warning,
                code: MEMBER_ON_PART_OF_UNION,
                message,
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[MEMBER_ON_PART_OF_UNION]
    }

    fn about(&self) -> &'static str {
        "A method or property used on a `User|Guest` value where one class of the union does not \
        declare it, which fails on the runs that hand it that class."
    }
}
