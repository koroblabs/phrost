//! An attribute a template reads off an object that has nothing by that name.
//!
//! `{{ invoice.totl }}` on an `Invoice` declaring `total()`: Twig's `getAttribute` tries the property
//! `totl`, then the methods `totl()`, `getTotl()`, `isTotl()` and `hasTotl()`, and finding none it
//! throws under `strict_variables` and renders nothing without it. Either way the template is wrong.
//!
//! Only where the index can account for every name the object could answer: a class, not an
//! interface an implementer may add to, nor one a subclass declaring the name extends; a hierarchy that
//! resolved whole; no `__get`, `__isset` or
//! `__call`, which make any name legal and which every Drupal entity has; and no `ArrayAccess`,
//! which Twig asks before it asks for a member. The rule is `undefined-method`'s for PHP.

use std::{ops::Range, path::Path};

use phrost_model::{Name, TextSize};
use phrost_sema::{ClassKind, MemberKind};
use phrost_twig::StepKind;

use super::variables::Typed;
use crate::view::IndexView;

/// One attribute read that nothing on the object answers.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TwigMissingAttribute {
    pub range: Range<usize>,
    pub class: Name,
    pub name: Box<str>,
    /// Written with parentheses, so only a method could answer it.
    pub called: bool,
}

impl IndexView<'_> {
    /// Every attribute `text` reads off an object whose class has nothing by that name.
    pub fn twig_missing_attributes(&self, path: &Path, text: &str) -> Vec<TwigMissingAttribute> {
        if self.skeleton.returns().twig_loaders().is_empty() {
            return Vec::new();
        }
        self.twig_missing_attributes_in(&Typed::of(self, path, text), text)
    }

    /// Every attribute a template already read reads off an object with nothing by that name.
    pub(super) fn twig_missing_attributes_in(
        &self,
        typed: &Typed<'_, '_>,
        text: &str,
    ) -> Vec<TwigMissingAttribute> {
        let zero = TextSize::from(0);
        let mut out = Vec::new();
        for (index, chain) in typed.reading().chains.iter().enumerate() {
            for (at, step) in chain.steps.iter().enumerate() {
                let called = match step.kind {
                    StepKind::Attribute => false,
                    StepKind::Method => true,
                    StepKind::Key | StepKind::Index => break,
                };
                if typed.loop_root(index, at) {
                    break;
                }
                let Some(receiver) = typed.chain_held(index, at) else {
                    break;
                };
                let Some(class) = self.class_of_held(zero, typed.hir(), &receiver) else {
                    break;
                };
                let name = &text[step.name.clone()];
                if self.twig_object_lacks(&class, name, !called) {
                    out.push(TwigMissingAttribute {
                        range: step.name.clone(),
                        class,
                        name: name.into(),
                        called,
                    });
                    break;
                }
            }
        }
        out
    }

    /// Whether nothing on `class` answers `name` the way Twig looks it up.
    fn twig_object_lacks(&self, class: &Name, name: &str, property: bool) -> bool {
        let fqn = class.as_str();
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            || self.class_kind(fqn) != Some(ClassKind::Class)
            || self.class_location(fqn).is_none()
            || fqn.eq_ignore_ascii_case("stdClass")
            || self.skeleton.answers_any_name(fqn)
        {
            return false;
        }
        let table = self.members(fqn);
        if table.is_incomplete()
            || ["__get", "__isset", "__call"]
                .iter()
                .any(|magic| table.find(MemberKind::Method, magic).is_some())
            || self.descends_from(fqn, "ArrayAccess", crate::resolve::HIERARCHY_DEPTH)
        {
            return false;
        }
        let capitalised = {
            let mut chars = name.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        };
        let methods = [name.to_owned()]
            .into_iter()
            .chain(["get", "is", "has"].map(|prefix| format!("{prefix}{capitalised}")))
            .collect::<Vec<_>>();
        let answers = |class: &str, declared: &dyn Fn(&str, MemberKind, &str) -> bool| {
            (property && declared(class, MemberKind::Property, name))
                || methods
                    .iter()
                    .any(|method| declared(class, MemberKind::Method, method))
        };
        if answers(fqn, &|class, kind, member| {
            self.members(class).find(kind, member).is_some()
        }) {
            return false;
        }
        // What renders a template often names the base it was handed -- `$this->application` typed
        // as the abstract `Application` -- while the object is a subclass declaring the member, and
        // Twig reads the object. Asked last, where a report is about to be made: it is a scan.
        !answers(fqn, &|class, kind, member| {
            self.a_subtype_declares(class, kind, member)
        })
    }
}
