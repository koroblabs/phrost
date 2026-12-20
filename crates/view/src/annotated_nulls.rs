//! A `/** @var T */` that takes a null off the value it annotates.
//!
//! `/** @var Grade $grade */ $grade = $grid->gradeFor($score);` over a `?Grade` says the call found
//! one, and PHP enforces nothing about it: on the run where it did not, the null goes on to whatever
//! takes a `Grade` and that is the `TypeError`. A real project shipped exactly that and fixed it
//! with a guard; PHPStan said nothing either, because the annotation is a subtype of what the call
//! returns.
//!
//! [`crate::assignments`] deliberately stays quiet about the same sites, and is right to by
//! default: taking a null off is usually the reason the tag was written, measured at 30 of 35
//! findings on one real project. So this is a separate question a project asks for -- whether
//! every such assertion is one it would rather see written as a guard.

use phrost_hir::FileHir;
use phrost_model::{Name, TextRange};

use crate::{
    references::SentinelReach,
    resolve::Held,
    variables::Naming,
    view::{FOLLOW_LIMIT, IndexView},
};

/// A local's `@var` that leaves out a null its value may hold.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AnnotatedNull {
    /// The value as written, which is what a guard goes after.
    pub range: TextRange,
    /// The variable the annotation names.
    pub variable: Name,
    /// The annotation, as written.
    pub annotation: String,
    /// What the value holds, rendered.
    pub given: String,
}

impl IndexView<'_> {
    /// Every annotated assignment in the current file whose `@var` admits no null and whose value
    /// may be one.
    ///
    /// Only a value that *may* be null: one that is null on every run annotated as a class is a
    /// placeholder the code fills later, and says something else. And never a `mixed` value, which
    /// PHP spells without a null of its own and which an annotation exists to describe.
    pub fn annotated_nulls(&self) -> Vec<AnnotatedNull> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        phrost_body::assignment_sites(hir)
            .into_iter()
            .filter_map(|site| {
                let phrost_body::AssignmentTarget::Variable(name) = &site.target else {
                    return None;
                };
                let annotation = site.annotation?;
                let path = site.value.as_ref()?;
                let at = site.value_range.start();
                let held = self.resolve_path(at, hir, path, FOLLOW_LIMIT)?;
                if self.null_reach_of(hir, &held) != SentinelReach::Possible
                    || self.is_mixed(hir, &held)
                {
                    return None;
                }
                let written = Held::Written(annotation);
                if self.null_reach_of(hir, &written) != SentinelReach::Impossible
                    || self.is_mixed(hir, &written)
                {
                    return None;
                }
                Some(AnnotatedNull {
                    range: site.value_range,
                    variable: name.clone(),
                    annotation: phrost_hir::render::render_type_ref(hir, annotation),
                    given: self.render_held(at, hir, &held, Naming::Short)?,
                })
            })
            .collect()
    }

    fn is_mixed(&self, hir: &FileHir, held: &Held) -> bool {
        self.kind_of_held(hir, held) == Some(phrost_model::BuiltinTy::Mixed)
    }
}
