//! What inlining a method takes before any call to it is looked at.

use phrost_model::{FileId, Name, TextRange, Visibility};
use phrost_view::{ClassKind, IndexView, MemberKind, inlined::InlinableMethod};

use super::{MethodInlining, in_file::InlinedIn};
use crate::{
    ChangeRefused, FileEdits, OtherFile, OtherFiles, ProjectChange, ProjectPlan, ReferenceTarget,
    SweepQuery, TextEdit,
    references::family::{ancestors_of, member_family},
};

#[derive(Clone, Debug)]
pub struct InlinePlan {
    pub(super) container: Option<Name>,
    pub(super) is_in_a_trait: bool,
    pub(super) file: FileId,
    pub(super) name_range: TextRange,
    pub(super) name: Box<str>,
    pub(super) method: InlinableMethod,
    pub(super) target: ReferenceTarget,
    /// What the body is indented by where it stands.
    pub(super) depth: String,
    /// Where the classes above its own are, whose code may call it by a name it works out.
    above: Vec<FileId>,
    is_private: bool,
    is_in_a_template: bool,
    query: SweepQuery,
}

impl InlinePlan {
    /// The plan for a method the file `view` is of declares.
    pub fn new(
        view: &IndexView<'_>,
        asked: MethodInlining,
        is_own: &dyn Fn(FileId) -> bool,
    ) -> Result<Self, ChangeRefused> {
        let gone = || ChangeRefused::because("The method has changed since this was offered.");
        let name = phrost_model::short_name(&asked.callable);
        let file = view.current_file_id().ok_or_else(gone)?;
        let site = view
            .signatures_of(&asked.callable)
            .into_iter()
            .find(|site| {
                site.container.as_ref().map(Name::as_str) == asked.container.as_deref()
                    && site.callable.as_str() == &*asked.callable
            })
            .ok_or_else(gone)?;
        if !is_own(file) {
            return Err(ChangeRefused::because(format!(
                "`{name}()` is not declared in this project's own code."
            )));
        }
        if let Some(attribute) = site.attributes.first() {
            return Err(ChangeRefused::here(
                view,
                site.name_range,
                format!("`#[{attribute}]` hands this method to something that calls it."),
            ));
        }
        let mut is_private = false;
        let target = match &site.container {
            None => {
                if view
                    .documentation_claims()
                    .iter()
                    .any(|claim| claim.name_range == site.name_range)
                {
                    return Err(ChangeRefused::because(format!(
                        "`{name}()` implements a hook, and what calls it is not in this project."
                    )));
                }
                ReferenceTarget::Function(site.callable.clone())
            }
            Some(class) => {
                let family = member_family(view, class, MemberKind::Method, name);
                if let Some(other) = family.declarers.iter().find(|other| *other != class) {
                    return Err(ChangeRefused::because(format!(
                        "`{}` declares `{name}()` too, and which of the two a call runs depends \
                         on the object.",
                        phrost_model::short_name(other.as_str()),
                    )));
                }
                if !family.complete {
                    return Err(ChangeRefused::because(format!(
                        "`{name}()` belongs to a class with too many others below it to check \
                         them all."
                    )));
                }
                if let Some(path) = view.configured_calls(class.as_str(), name).first() {
                    return Err(ChangeRefused::because(format!(
                        "`{}::{name}()` is named in {}, which calls it.",
                        phrost_model::short_name(class.as_str()),
                        path.file_name().unwrap_or_default().to_string_lossy(),
                    )));
                }
                is_private = view
                    .member_location(class.as_str(), MemberKind::Method, name)
                    .and_then(|location| location.member_modifiers)
                    .is_some_and(|modifiers| modifiers.visibility == Visibility::Private);
                ReferenceTarget::MemberFamily {
                    declarers: vec![class.clone()],
                    kind: MemberKind::Method,
                    name: site.callable.clone(),
                    complete: true,
                }
            }
        };
        let method = view
            .inlinable_method(site.name_range)
            .ok_or_else(|| ChangeRefused::because(format!("`{name}()` has no body.")))?
            .map_err(|refused| ChangeRefused::here(view, refused.at, refused.why))?;
        let mut above: Vec<FileId> = site
            .container
            .iter()
            .flat_map(|class| ancestors_of(view, class.as_str()))
            .filter_map(|class| view.class_location(class.as_str()))
            .map(|location| location.file)
            .filter(|&other| other != file)
            .collect();
        above.sort_unstable();
        above.dedup();
        Ok(Self {
            above,
            is_in_a_trait: site.container.as_ref().is_some_and(|class| {
                view.class_header(class.as_str())
                    .is_some_and(|header| header.kind == ClassKind::Trait)
            }),
            is_in_a_template: site.container.is_some()
                && !is_private
                && view.a_template_writes(name),
            container: site.container,
            file,
            name_range: site.name_range,
            name: name.into(),
            depth: view.indentation_at(method.code.range.start()),
            method,
            query: target.sweep_query(view),
            target,
            is_private,
        })
    }
}

impl ProjectPlan for InlinePlan {
    type Answer = InlinedIn;

    fn query(&self) -> &SweepQuery {
        &self.query
    }

    fn in_file(&self, view: &IndexView<'_>) -> Result<Option<InlinedIn>, ChangeRefused> {
        self.inlined_in(view)
    }

    fn above(&self) -> &[FileId] {
        &self.above
    }

    fn in_file_above(&self, view: &IndexView<'_>) -> Result<Option<InlinedIn>, ChangeRefused> {
        let Some(file) = view.current_file_id() else {
            return Ok(None);
        };
        Ok(Some(InlinedIn {
            computes_a_name: view.calls_a_computed_name(),
            ..InlinedIn::of(file)
        }))
    }

    fn edits(answer: &InlinedIn) -> &[TextEdit] {
        &answer.edits
    }

    fn finish(
        &self,
        answers: Vec<InlinedIn>,
        _: OtherFiles<'_>,
    ) -> Result<ProjectChange, ChangeRefused> {
        let name = &self.name;
        let sum = |count: fn(&InlinedIn) -> usize| -> usize { answers.iter().map(count).sum() };
        if sum(|answer| answer.calls) == 0 {
            return Err(ChangeRefused::because(format!(
                "Nothing in this project's code calls `{name}()`, so there is nowhere to put it."
            )));
        }
        if !answers.iter().any(|answer| answer.file == self.file) {
            return Err(ChangeRefused::because(
                "The file declaring this cannot be read.",
            ));
        }
        let mut notes = Vec::new();
        let unseen = match self.is_private {
            true => 0,
            false => sum(|answer| answer.unseen),
        };
        if unseen > 0 {
            notes.push(format!(
                "{unseen} {} to `{name}()` on a value whose class is not known: check that none \
                 meant this one, which is gone.",
                match unseen {
                    1 => "call",
                    _ => "calls",
                },
            ));
        }
        if self.is_in_a_template {
            notes.push(format!(
                "A Twig template writes `{name}`: check it if that is a call to this.",
            ));
        }
        if answers.iter().any(|answer| answer.computes_a_name) {
            notes.push(format!(
                "Its class calls a method by a name it works out as it runs: check that it is \
                 never `{name}`.",
            ));
        }
        if let Some(scalar) = self.method.converts_to {
            notes.push(format!(
                "`{name}()` is declared to return `{scalar}` and converted its value to one; \
                 written in place, nothing does.",
            ));
        }
        let moved = sum(|answer| answer.after_reads);
        if moved > 0 {
            notes.push(format!(
                "{moved} {} now called after a property is read: check that none of them \
                 changes it.",
                match moved {
                    1 => "argument is",
                    _ => "arguments are",
                },
            ));
        }
        let mentions = sum(|answer| answer.mentions);
        if mentions > 0 {
            notes.push(format!(
                "{mentions} {} still {} `{name}()`.",
                match mentions {
                    1 => "comment",
                    _ => "comments",
                },
                match mentions {
                    1 => "names",
                    _ => "name",
                },
            ));
        }
        let files = answers
            .into_iter()
            .filter(|answer| !answer.edits.is_empty())
            .map(|answer| FileEdits {
                file: OtherFile::Indexed(answer.file),
                edits: answer.edits,
            })
            .collect();
        Ok(ProjectChange { files, notes })
    }
}
