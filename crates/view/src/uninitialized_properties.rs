//! A typed property nothing initialises before it can be read.
//!
//! A property with a type and no default starts *uninitialized*, not `null`, and reading it is an
//! `Error`: "must not be accessed before initialization". PHPStan reports the declaration when no
//! constructor writes it (`checkUninitializedProperties`, off by default) and Psalm calls it
//! `MissingConstructor`; this is the same question, asked of the same evidence.
//!
//! What counts as initialising it, in this file and for this class:
//!
//! - a default, or promotion in the constructor -- both are the write itself;
//! - a `$this->name = ...` in the constructor, or in a method the framework calls first
//!   (PHPUnit's `setUp()`, see the framework seam's `initializing_methods`), or in a method of the
//!   class one of those calls through `$this->` -- a constructor that delegates to `init()` is
//!   ordinary;
//! - a `$this->$name = ...` in any of those, which may write every property and so initialises all
//!   of them -- BookStack's `applySettingsFromArray()` loops over its settings that way;
//! - any `$x->name = ...` in a **static** method of the class: the named-constructor shape,
//!   `$instance = new static(); $instance->repo = ...; return $instance;`, which is how Drupal's
//!   `create()` fills a plugin.
//!
//! Asked for, not on by default, for the reason PHPStan's is opt-in: an object a library hydrates
//! -- an ORM entity, a DTO a serializer fills -- is initialised by code that is not in the class,
//! and nothing here can see it. Abstract classes are left to their subclasses, and traits to the
//! classes that use them.

use phrost_body::{AssignmentTarget, CallTarget, PathRoot};
use phrost_hir::{BodyId, ClassKind, FileHir, MemberData, MemberKind};
use phrost_model::{Name, TextRange};

use crate::IndexView;

/// One typed property nothing in its class initialises.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UninitializedProperty {
    /// The property's name where it is declared.
    pub range: TextRange,
    pub class: Name,
    pub property: Name,
}

impl IndexView<'_> {
    /// Every typed property in the current file that its class never initialises.
    pub fn uninitialized_properties(&self) -> Vec<UninitializedProperty> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        let mut out = Vec::new();
        let mut writes = None;
        let mut calls = None;
        let mut computed = None;
        for (_, class) in hir.classes() {
            if class.kind != ClassKind::Class || class.modifiers.is_abstract {
                continue;
            }
            let members: Vec<&MemberData> = hir
                .member_list(class.members)
                .iter()
                .map(|&member| hir.member(member))
                .collect();
            let candidates: Vec<&MemberData> = members
                .iter()
                .copied()
                .filter(|member| {
                    member.kind == MemberKind::Property
                        && !member.modifiers.is_static()
                        && member.type_ref.is_some()
                        && !member.has_default
                        && !member.from_docblock
                        && member.hooks.is_empty()
                })
                .collect();
            if candidates.is_empty() {
                continue;
            }
            let Some(fqn) = self.enclosing_class(class.body_range.start()) else {
                continue;
            };
            let writes = writes.get_or_insert_with(|| phrost_body::assignment_sites(hir));
            let calls = calls.get_or_insert_with(|| phrost_body::call_sites(hir));
            let computed = computed.get_or_insert_with(|| phrost_body::computed_this_writes(hir));
            let Some(initialized) =
                self.initialized_names(hir, fqn.as_str(), &members, writes, calls, computed)
            else {
                continue;
            };
            for member in candidates {
                if !initialized
                    .iter()
                    .any(|name| name.as_str() == member.name.as_str())
                {
                    out.push(UninitializedProperty {
                        range: member.name_range,
                        class: fqn.clone(),
                        property: member.name.clone(),
                    });
                }
            }
        }
        out
    }

    /// The properties a class writes where a write initialises them -- see the module's list --
    /// or `None` when an initialising body writes a property it names only at runtime.
    fn initialized_names(
        &self,
        hir: &FileHir,
        fqn: &str,
        members: &[&MemberData],
        writes: &[phrost_body::AssignmentSite],
        calls: &[phrost_body::CallSite],
        computed: &[TextRange],
    ) -> Option<Vec<Name>> {
        let methods: Vec<&MemberData> = members
            .iter()
            .copied()
            .filter(|member| member.kind == MemberKind::Method)
            .collect();
        let body_range = |body: Option<BodyId>| body.map(|body| hir.body(body).range);
        let mut names: Vec<Name> = Vec::new();

        // Promotion is the constructor's write.
        for method in &methods {
            if method.name.as_str().eq_ignore_ascii_case("__construct") {
                for &param in hir.param_list(method.params) {
                    let param = hir.param(param);
                    if param.promotion.is_some() {
                        names.push(param.name.clone());
                    }
                }
            }
        }

        // The constructor and what the framework calls first, then whatever those reach through
        // `$this->` -- bounded by the number of methods, since each is added once.
        let mut initializers: Vec<usize> = methods
            .iter()
            .enumerate()
            .filter(|(_, method)| {
                method.name.as_str().eq_ignore_ascii_case("__construct")
                    || self.skeleton.initializes(fqn, method.name.as_str())
            })
            .map(|(at, _)| at)
            .collect();
        let mut next = 0;
        while next < initializers.len() {
            let Some(range) = body_range(methods[initializers[next]].body) else {
                next += 1;
                continue;
            };
            for call in calls {
                let CallTarget::Member { receiver, name } = &call.target else {
                    continue;
                };
                if !range.contains_range(call.range)
                    || !matches!(receiver.root, PathRoot::This)
                    || !receiver.steps.is_empty()
                {
                    continue;
                }
                if let Some(at) = methods
                    .iter()
                    .position(|method| method.name.as_str().eq_ignore_ascii_case(name.as_str()))
                    && !initializers.contains(&at)
                {
                    initializers.push(at);
                }
            }
            next += 1;
        }
        let initializing: Vec<TextRange> = initializers
            .iter()
            .filter_map(|&at| body_range(methods[at].body))
            .collect();
        if computed.iter().any(|write| {
            initializing
                .iter()
                .any(|range| range.contains_range(*write))
        }) {
            return None;
        }
        let factories: Vec<TextRange> = methods
            .iter()
            .filter(|method| method.modifiers.is_static())
            .filter_map(|method| body_range(method.body))
            .collect();

        for write in writes {
            let AssignmentTarget::Property { receiver, name } = &write.target else {
                continue;
            };
            let at = write.target_range;
            let through_this = matches!(receiver.root, PathRoot::This) && receiver.steps.is_empty();
            if (through_this && initializing.iter().any(|range| range.contains_range(at)))
                || factories.iter().any(|range| range.contains_range(at))
            {
                names.push(name.clone());
            }
        }
        Some(names)
    }
}
