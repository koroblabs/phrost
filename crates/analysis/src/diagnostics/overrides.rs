//! A method that does not fit the one it overrides.
//!
//! A fatal error at class load, before any of the class runs -- so unlike most findings this one is
//! not about a branch nobody took. The declaration it has to fit is in another file, which is why
//! this check lives here and not in a linter.
//!
//! Only what is exact. PHP's variance rules for parameter and return *types* need a subtyping
//! relation this does not have, and half of one reports correct code.

use phrost_model::Visibility;
use phrost_view::{Incompatible, IndexView, MemberKind};

use super::{Check, Diagnostic, Severity};

pub(crate) const BAD_OVERRIDE: &str = "bad-override";
pub(crate) const NOTHING_TO_OVERRIDE: &str = "nothing-to-override";

pub(super) struct BadOverride;

/// A `#[\Override]` with nothing above it to override.
///
/// Its own code rather than a sixth reason of [`BadOverride`], because the two say different things
/// to a reader: that one is "your declaration does not fit the one above it", and this is "there is
/// no declaration above it at all". A person filtering one may well want the other.
pub(super) struct NothingToOverride;

impl Check for NothingToOverride {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for empty in view.empty_overrides() {
            out.push(Diagnostic {
                range: empty.range,
                // A fatal at class load, like its neighbour: the class does not load at all.
                severity: Severity::Error,
                code: NOTHING_TO_OVERRIDE,
                message: match empty.is_constructor {
                    _ if empty.kind == MemberKind::Property => format!(
                        "${} is #[\\Override] and nothing above it declares that property",
                        empty.method
                    ),
                    _ if matches!(empty.kind, MemberKind::ClassConstant | MemberKind::EnumCase) => {
                        format!(
                            "{} is #[\\Override] and nothing above it declares that constant",
                            empty.method
                        )
                    }
                    true => format!(
                        "{}() is #[\\Override] and a constructor, which PHP never counts as overriding",
                        empty.method
                    ),
                    false => format!(
                        "{}() is #[\\Override] and nothing above it declares that name",
                        empty.method
                    ),
                },
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[NOTHING_TO_OVERRIDE]
    }

    fn about(&self) -> &'static str {
        "A `#[Override]` on a method, property or constant that nothing above the class declares, \
        or on a constructor, which PHP never counts as overriding."
    }
}

impl Check for BadOverride {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.bad_overrides() {
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Error,
                code: BAD_OVERRIDE,
                message: format!(
                    "{}() cannot override {}::{}(): {}",
                    found.method,
                    found.parent,
                    found.method,
                    explain(&found.because)
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[BAD_OVERRIDE]
    }

    fn about(&self) -> &'static str {
        "A method that cannot override the one above it: the parent is final, staticness changed, \
        visibility narrowed, parameters dropped, or a new required one added."
    }
}

fn explain(because: &Incompatible) -> String {
    match because {
        Incompatible::ParentIsFinal => "the declaration above it is final".to_owned(),
        Incompatible::StaticnessChanged { was_static: true } => {
            "the declaration above it is static and this is not".to_owned()
        }
        Incompatible::StaticnessChanged { was_static: false } => {
            "this is static and the declaration above it is not".to_owned()
        }
        Incompatible::VisibilityReduced { was, now } => {
            format!("{} cannot narrow to {}", word(*was), word(*now))
        }
        Incompatible::FewerParameters { was, now } => format!(
            "it takes {now} parameter{} where {was} {} declared",
            match now {
                1 => "",
                _ => "s",
            },
            match was {
                1 => "is",
                _ => "are",
            }
        ),
        Incompatible::AddedRequired { name } => {
            format!("${name} is required here and the declaration above it has no such parameter")
        }
    }
}

fn word(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "public",
        Visibility::Protected => "protected",
        Visibility::Private => "private",
    }
}

pub(crate) const WIDENED_DOC_PROPERTY: &str = "widened-doc-property";
pub(crate) const NARROWED_DOC_PROPERTY: &str = "narrowed-doc-property";

/// A property whose docblock type admits more than the one it replaces documents.
///
/// PHP checks a native property type for invariance and nothing about a `@var`, so the parent's
/// promise is the only thing broken -- and it is broken for every read: code written against
/// `Connection::$client` as a `Redis` gets the `RedisCluster` a subclass documented. PHPStan
/// reports it as `is not covariant` from level 3.
pub(super) struct WidenedDocProperty;

/// The other half, asked for: a property whose docblock type admits *less* than the one it
/// replaces, so a write through the parent may store what the subclass does not admit.
///
/// Asked for because it is how a subclass says what it holds -- `$upgrader` documented as the
/// `Theme_Upgrader` it is, under a parent's `WP_Upgrader` -- and PHPStan reports it only with
/// `reportMaybesInPropertyPhpDocTypes`, which is off unless a project sets it. Psalm reports both.
pub(super) struct NarrowedDocProperty;

impl Check for WidenedDocProperty {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.variant_doc_properties() {
            if !found.widened {
                continue;
            }
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: WIDENED_DOC_PROPERTY,
                message: format!(
                    "${} is documented as {}, which admits more than the {} that {} documents",
                    found.property, found.now, found.was, found.parent
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[WIDENED_DOC_PROPERTY]
    }

    fn about(&self) -> &'static str {
        "A property whose docblock type admits more than the parent's documents, so code written \
        against the parent can read a value it never expected."
    }
}

impl Check for NarrowedDocProperty {
    fn asked_for(&self) -> Option<&'static str> {
        Some(NARROWED_DOC_PROPERTY)
    }

    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.variant_doc_properties() {
            if found.widened {
                continue;
            }
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: NARROWED_DOC_PROPERTY,
                message: format!(
                    "${} is documented as {}, narrower than the {} that {} documents, so a write through {} may store what this does not admit",
                    found.property, found.now, found.was, found.parent, found.parent
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[NARROWED_DOC_PROPERTY]
    }

    fn about(&self) -> &'static str {
        "A property whose docblock type admits less than the parent's, so a write through the \
        parent may store something the subclass does not admit."
    }
}
