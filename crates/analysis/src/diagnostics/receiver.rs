//! A member reached through a value no object can be.
//!
//! `$name->format()` where `$name` is a string. PHP raises `Call to a member function format() on
//! string` and stops, so unlike everything else about a receiver this is not an absence of knowledge
//! -- it is proof, and the one case where saying nothing costs a person a runtime fatal.
//!
//! Its own check rather than part of the undefined-member one, because the two answer different
//! questions: that one asks whether a class has a member, and this one asks whether there is a class
//! at all. A value that is a string has no member table to be missing from.

use phrost_view::{IndexView, MemberAccessOutcome, MemberKind};

use super::{Check, Diagnostic, Severity};

pub(crate) const NON_OBJECT_RECEIVER: &str = "non-object-receiver";
pub(crate) const POSSIBLY_NON_OBJECT_RECEIVER: &str = "possibly-non-object-receiver";

/// A member reached through a union that may be a scalar as well as the class it resolved on.
///
/// `$date->format()` on `DateTime|int`. The `null` half of the same question has always been
/// reported, and `false` beside it; a scalar is the same fatal on a method and the same warning on
/// a property, and the receiver's declared or inferred type says it can arrive.
///
/// Asked for, beside `member-on-part-of-union`, because it is the same level-7 reading of a union:
/// Laravel's `artisan()` is declared `PendingCommand|int` and is the command on every run a test
/// makes, which was 315 of 343 findings on its tree.
pub(super) struct PossiblyNonObjectReceiver;

impl Check for PossiblyNonObjectReceiver {
    fn asked_for(&self) -> Option<&'static str> {
        Some(POSSIBLY_NON_OBJECT_RECEIVER)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for access in view.member_accesses().iter() {
            let Some(kind) = access.scalar_on else {
                continue;
            };
            out.push(Diagnostic {
                range: access.range,
                severity: Severity::Warning,
                code: POSSIBLY_NON_OBJECT_RECEIVER,
                message: format!(
                    "Cannot {} {} on {}, which this may be",
                    match access.kind {
                        MemberKind::Method => "call method",
                        _ => "access property",
                    },
                    match access.kind {
                        MemberKind::Method => format!("{}()", access.name),
                        _ => format!("${}", access.name),
                    },
                    kind.as_str()
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[POSSIBLY_NON_OBJECT_RECEIVER]
    }

    fn about(&self) -> &'static str {
        "A method call or property read on a value that may be a scalar as well as an object, \
        such as `DateTime|int`, which on the runs where it is not an object is an `Error` for a \
        call and a warning for a read."
    }
}

pub(super) struct NonObjectReceiver;

impl Check for NonObjectReceiver {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for access in view.member_accesses().iter() {
            let MemberAccessOutcome::NotAnObject { kind } = access.outcome else {
                continue;
            };
            out.push(Diagnostic {
                range: access.range,
                // An error: PHP stops, which is the difference between this and a nullable receiver
                // that may or may not arrive.
                severity: Severity::Error,
                code: NON_OBJECT_RECEIVER,
                message: format!(
                    "Cannot {} {} on {}",
                    match access.kind {
                        MemberKind::Method => "call method",
                        MemberKind::Property => "access property",
                        MemberKind::ClassConstant | MemberKind::EnumCase => "read constant",
                    },
                    match access.kind {
                        MemberKind::Method => format!("{}()", access.name),
                        _ => format!("${}", access.name),
                    },
                    kind.as_str()
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[NON_OBJECT_RECEIVER]
    }

    fn about(&self) -> &'static str {
        "A method call or property read on a value that can only be a scalar, such as \
        `$name->format()` on a string: an `Error` for a call, a warning and null for a read."
    }
}
