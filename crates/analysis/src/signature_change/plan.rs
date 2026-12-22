//! What a change to one signature reaches: the declarations that move with it, the files to ask,
//! and what the answers come to.

use std::{path::Path, sync::Arc};

use phrost_model::{FileId, Name, TextRange, TextSize, Visibility};
use phrost_view::{
    ClassKind, DefinitionFileRule, IndexView, MemberKind, signature_sites::SignatureSite,
};

use super::{
    CONSTRUCTOR, ParameterEdit, SignatureChange, can_change, contract_of, declared_elsewhere,
    in_file::FileChange, trades_places,
};
use crate::{
    ChangeRefused, FileEdits, OtherFile, OtherFiles, ProjectChange, ProjectPlan, ReferenceTarget,
    SweepQuery, TextEdit,
    container_definition::{Arguments, Definition, Listed},
    project_plan::may_be_called_by_a_computed_name,
    references::family::{ancestors_of, files_of_relatives, member_family},
};

/// One change, with everything about it that the class table answers.
#[derive(Clone, Debug)]
pub struct ChangePlan {
    pub(super) change: SignatureChange,
    /// Every class whose declaration changes. Empty for a function.
    pub(super) declarers: Vec<Name>,
    pub(super) target: ReferenceTarget,
    /// The parameter, and the one it trades places with.
    pub(super) first: Box<str>,
    pub(super) second: Option<Name>,
    /// Whether a call may be given `name: $value`.
    pub(super) may_label: bool,
    is_private: bool,
    /// Whether some template writes the method's name. It may be a call to it, and which class it
    /// would be on is not known.
    is_in_a_template: bool,
    /// Whether a container could tell by type what the parameters that change are handed.
    by_type: bool,
    query: SweepQuery,
    /// Files outside the sweep that may hold a `new static(...)` running this constructor, or a
    /// `$this->$name()` calling this method.
    above: Vec<FileId>,
    definitions: Vec<(Arc<Path>, TextRange, Name)>,
    rule: Option<DefinitionFileRule>,
}

impl ChangePlan {
    /// The plan for a change offered over the file `view` is of. `is_own` says whether a file is
    /// this project's to edit.
    pub fn new(
        view: &IndexView<'_>,
        change: SignatureChange,
        is_own: &dyn Fn(FileId) -> bool,
    ) -> Result<Self, ChangeRefused> {
        let site = view
            .signatures_of(&change.callable)
            .into_iter()
            .find(|site| {
                site.container.as_ref().map(Name::as_str) == change.container.as_deref()
                    && site.callable.as_str() == &*change.callable
            })
            .filter(|site| still_stands(site, &change))
            .ok_or_else(|| {
                ChangeRefused::because("The signature has changed since this was offered.")
            })?;
        let name = short(&change.callable).to_owned();
        if !view.current_file_id().is_some_and(is_own) {
            return Err(ChangeRefused::because(format!(
                "`{name}()` is not declared in this project's own code."
            )));
        }
        if site.container.is_none()
            && view
                .documentation_claims()
                .iter()
                .any(|claim| claim.name_range == site.name_range)
        {
            return Err(ChangeRefused::because(format!(
                "`{name}()` implements a hook, and what calls it decides what it is passed."
            )));
        }

        let contract = contract_of(view, &site);
        if let Some(declarer) = declared_elsewhere(view, &contract, &name, is_own) {
            return Err(ChangeRefused::because(format!(
                "`{name}()` is also declared by `{}`, which is not in this project's own code.",
                short(declarer.as_str())
            )));
        }

        let is_constructor = site.container.is_some() && name.eq_ignore_ascii_case(CONSTRUCTOR);
        let declarers = match &site.container {
            None => Vec::new(),
            Some(class) if is_constructor => {
                constructor_is_its_own(view, class)?;
                vec![class.clone()]
            }
            Some(class) => family(view, class, &name, is_own)?,
        };
        // Whatever calls it from there leaves an optional one out.
        let leaves_calls = change.leaves_calls();
        for class in declarers.iter().filter(|_| !leaves_calls) {
            if let Some(path) = view.configured_calls(class.as_str(), &name).first() {
                return Err(ChangeRefused::because(format!(
                    "`{}::{name}()` is named in {}, and what calls it from there decides what it \
                     is passed.",
                    short(class.as_str()),
                    file_name(path),
                )));
            }
        }

        let target = match declarers.is_empty() {
            true => ReferenceTarget::Function(site.callable.clone()),
            false => ReferenceTarget::MemberFamily {
                declarers: declarers.clone(),
                kind: MemberKind::Method,
                name: site.callable.clone(),
                complete: true,
            },
        };
        let mut built: Vec<Name> = Vec::new();
        let mut above = Vec::new();
        if is_constructor && let Some(class) = declarers.first() {
            built.push(class.clone());
            built.extend(view.classes_reaching_constructor(class.as_str()));
            above.extend(
                ancestors_of(view, class.as_str())
                    .iter()
                    .filter_map(|above| view.class_location(above.as_str()))
                    .map(|location| location.file),
            );
            above.sort_unstable();
            above.dedup();
        }
        if !is_constructor
            && !leaves_calls
            && let Some(class) = &site.container
        {
            above = files_of_relatives(view, class);
        }
        let mut definitions = Vec::new();
        let mut rule = None;
        for class in built.into_iter().filter(|_| !leaves_calls) {
            let Some((sites, read_by)) = view.definitions_naming(class.as_str()) else {
                continue;
            };
            rule = Some(read_by);
            definitions.extend(
                sites
                    .into_iter()
                    .map(|(path, range)| (path, range, class.clone())),
            );
        }

        let is_private = site.container.as_ref().is_some_and(|class| {
            view.member_location(class.as_str(), MemberKind::Method, &name)
                .and_then(|location| location.member_modifiers)
                .is_some_and(|modifiers| modifiers.visibility == Visibility::Private)
        });
        Ok(Self {
            first: change.parameter.clone(),
            second: site
                .parameters
                .get(change.at + 1)
                .map(|parameter| parameter.name.clone()),
            may_label: view.has_named_arguments(),
            query: target.sweep_query(view),
            is_private,
            is_in_a_template: site.container.is_some()
                && !leaves_calls
                && !is_private
                && !is_constructor
                && view.a_template_writes(&name),
            by_type: is_constructor
                && match &change.edit {
                    ParameterEdit::Remove => site.parameters[change.at].is_an_object,
                    ParameterEdit::MoveRight => site.parameters[change.at..=change.at + 1]
                        .iter()
                        .all(|parameter| parameter.is_an_object),
                    ParameterEdit::Add(_) => false,
                },
            change,
            declarers,
            target,
            above,
            definitions,
            rule,
        })
    }

    pub(super) fn name(&self) -> &str {
        short(&self.change.callable)
    }

    pub(super) fn is_constructor(&self) -> bool {
        self.change.container.is_some() && self.name().eq_ignore_ascii_case(CONSTRUCTOR)
    }

    pub(super) fn put_together(
        &self,
        answers: Vec<FileChange>,
        read: OtherFiles<'_>,
    ) -> Result<ProjectChange, ChangeRefused> {
        let (mut files, defined) = self.definitions(read)?;
        let calls: usize = answers.iter().map(|answer| answer.calls).sum();
        let added = matches!(self.change.edit, ParameterEdit::Add(_));
        let unbuilt = calls == 0 && !defined && !self.is_private && !added;
        if unbuilt && !self.by_type {
            return Err(ChangeRefused::because(format!(
                "Nothing in this project's code calls `{}()`, so what does call it cannot be seen \
                 or changed.",
                self.name()
            )));
        }
        // A label is matched against the class the object turns out to be.
        if answers.iter().any(|answer| answer.labelled)
            && let Some(at) = answers.iter().find_map(|answer| answer.named_otherwise)
        {
            return Err(ChangeRefused {
                why: "A call names this parameter, and one of the declarations calls it something \
                      else."
                    .to_owned(),
                at: Some((OtherFile::Indexed(at.0), at.1)),
            });
        }

        let unseen: usize = match self.change.leaves_calls() {
            true => 0,
            false => answers.iter().map(|answer| answer.unseen).sum(),
        };
        let handed: usize = answers.iter().map(|answer| answer.handed).sum();
        let dropped: usize = answers.iter().map(|answer| answer.dropped).sum();
        let mut notes = Vec::new();
        if unbuilt {
            notes.push(format!(
                "Nothing in this project's code builds `{}`: fine if a container does, by the \
                 types of its parameters, and worth a look if not.",
                self.change.container.as_deref().map_or("it", short),
            ));
        }
        if unseen > 0 {
            notes.push(format!(
                "{unseen} {} to `{}()` on a value whose class is not known {} left as written.",
                plural(unseen, "call", "calls"),
                self.name(),
                plural(unseen, "was", "were"),
            ));
        }
        if handed > 0 {
            notes.push(format!(
                "`{}()` is handed over as a callable in {handed} {}: check that nothing calls it \
                 with more than it used to take.",
                self.name(),
                plural(handed, "place", "places"),
            ));
        }
        if self.is_in_a_template {
            notes.push(format!(
                "A Twig template writes `{}`: check it if that is a call to this.",
                self.name(),
            ));
        }
        if answers.iter().any(|answer| answer.computes_a_name) {
            notes.push(may_be_called_by_a_computed_name(self.name()));
        }
        if dropped > 0 {
            notes.push(format!(
                "{dropped} removed {} called something: check that nothing relied on the call.",
                plural(dropped, "argument", "arguments"),
            ));
        }
        files.extend(
            answers
                .into_iter()
                .filter(|answer| !answer.edits.is_empty())
                .map(|answer| FileEdits {
                    file: OtherFile::Indexed(answer.file),
                    edits: answer.edits,
                }),
        );
        Ok(ProjectChange { files, notes })
    }

    /// The edits to every definition that lists the constructor's arguments, and whether anything
    /// defines the class at all.
    fn definitions(&self, read: OtherFiles<'_>) -> Result<(Vec<FileEdits>, bool), ChangeRefused> {
        let mut out: Vec<FileEdits> = Vec::new();
        let mut defined = false;
        let Some(rule) = &self.rule else {
            return Ok((out, false));
        };
        for (path, range, class) in &self.definitions {
            let file = OtherFile::Configuration(Arc::clone(path));
            let refuse = |why: &str| ChangeRefused {
                why: why.to_owned(),
                at: Some((file.clone(), *range)),
            };
            let text = (read.0)(&file).ok_or_else(|| refuse("This file cannot be read."))?;
            // The index may be a moment behind the buffer.
            let written = text.get(usize::from(range.start())..usize::from(range.end()));
            if !written.is_some_and(|written| {
                written
                    .trim_start_matches('\\')
                    .eq_ignore_ascii_case(class.as_str())
            }) {
                return Err(refuse("This file has changed since it was indexed."));
            }
            let Some(definition) = Definition::at(&text, usize::from(range.start()), rule) else {
                continue;
            };
            defined = true;
            if matches!(self.change.edit, ParameterEdit::Add(_)) {
                return Err(refuse(
                    "This service is built by the container, which has no value for the new \
                     parameter. An optional one would do.",
                ));
            }
            let list = match definition.arguments(rule) {
                Some(Arguments::Automatic | Arguments::None { .. }) => continue,
                Some(Arguments::Listed(list)) => list,
                None => {
                    return Err(refuse(
                        "This service's arguments are given in a way that cannot be rewritten.",
                    ));
                }
            };
            let edits = self
                .relisted(&text, &list)
                .ok_or_else(|| refuse("This service's arguments cannot be rewritten."))?;
            if edits.is_empty() {
                continue;
            }
            match out.iter_mut().find(|other| other.file == file) {
                Some(other) => other.edits.extend(edits),
                None => out.push(FileEdits { file, edits }),
            }
        }
        Ok((out, defined))
    }

    fn relisted(&self, text: &str, list: &Listed<'_>) -> Option<Vec<TextEdit>> {
        let at = self.change.at;
        let Some(item) = list.places.get(at) else {
            return Some(Vec::new());
        };
        let edit = |range: std::ops::Range<usize>, text: String| {
            Some(TextEdit {
                range: TextRange::new(
                    TextSize::try_from(range.start).ok()?,
                    TextSize::try_from(range.end).ok()?,
                ),
                text,
            })
        };
        let next = list.places.get(at + 1);
        if self.change.edit == ParameterEdit::MoveRight {
            // One without the other: an optional argument is left to its default, and a list has
            // no way to name the one it does give.
            let next = next?;
            return Some(vec![
                edit(item.clone(), text[next.clone()].to_owned())?,
                edit(next.clone(), text[item.clone()].to_owned())?,
            ]);
        }
        let line = |offset: usize| text[..offset].rfind('\n').map_or(0, |at| at + 1);
        let gone = match (next, at.checked_sub(1)) {
            (Some(next), _) if list.on_lines => {
                // Its own lines, and not a comment over the next one.
                let ends = text[item.end..]
                    .find('\n')
                    .map_or(text.len(), |n| item.end + n + 1);
                line(item.start)..ends.min(line(next.start))
            }
            (Some(next), _) => item.start..next.start,
            (None, Some(_)) if list.on_lines => line(item.start).checked_sub(1)?..item.end,
            (None, Some(before)) => list.places[before].end..item.end,
            // Nothing after the key would be a null and not an empty list.
            (None, None) if list.on_lines => {
                let key = text[..line(item.start)].trim_end().len();
                return Some(vec![edit(key..item.end, " []".to_owned())?]);
            }
            (None, None) => item.clone(),
        };
        Some(vec![edit(gone, String::new())?])
    }
}

impl ProjectPlan for ChangePlan {
    type Answer = FileChange;

    fn query(&self) -> &SweepQuery {
        &self.query
    }

    fn above(&self) -> &[FileId] {
        &self.above
    }

    fn in_file_above(&self, view: &IndexView<'_>) -> Result<Option<FileChange>, ChangeRefused> {
        if self.is_constructor() {
            return self.late_constructions_in(view).map(|()| None);
        }
        Ok(view.current_file_id().map(|file| FileChange {
            computes_a_name: view.calls_a_computed_name(),
            ..FileChange::of(file)
        }))
    }

    fn in_file(&self, view: &IndexView<'_>) -> Result<Option<FileChange>, ChangeRefused> {
        self.changed_in(view)
    }

    fn edits(answer: &FileChange) -> &[TextEdit] {
        &answer.edits
    }

    fn finish(
        &self,
        answers: Vec<FileChange>,
        read: OtherFiles<'_>,
    ) -> Result<ProjectChange, ChangeRefused> {
        self.put_together(answers, read)
    }
}

/// Whether the signature still has what the change is about.
fn still_stands(site: &SignatureSite, change: &SignatureChange) -> bool {
    let named = site
        .parameters
        .get(change.at)
        .is_some_and(|parameter| parameter.name.as_str() == &*change.parameter);
    can_change(site)
        && match change.edit {
            ParameterEdit::Remove => named && !site.parameters[change.at].is_variadic,
            ParameterEdit::MoveRight => named && trades_places(site, change.at),
            ParameterEdit::Add(_) => site.parameters.len() == change.at,
        }
}

/// A constructor is a contract only where it, or one above it, is declared without a body:
/// otherwise each class's is its own.
fn constructor_is_its_own(view: &IndexView<'_>, class: &Name) -> Result<(), ChangeRefused> {
    let above = ancestors_of(view, class.as_str());
    for above in std::iter::once(class.clone()).chain(above) {
        if !view.declares_member(above.as_str(), MemberKind::Method, CONSTRUCTOR) {
            continue;
        }
        let an_interface = view
            .class_header(above.as_str())
            .is_some_and(|header| header.kind == ClassKind::Interface);
        let abstract_there = view
            .member_location(above.as_str(), MemberKind::Method, CONSTRUCTOR)
            .and_then(|location| location.member_modifiers)
            .is_some_and(|modifiers| modifiers.is_abstract);
        if an_interface || abstract_there {
            return Err(ChangeRefused::because(format!(
                "`{}` declares this constructor for every class below it.",
                short(above.as_str())
            )));
        }
    }
    Ok(())
}

/// Every class whose declaration of the method has to change with this one.
fn family(
    view: &IndexView<'_>,
    class: &Name,
    name: &str,
    is_own: &dyn Fn(FileId) -> bool,
) -> Result<Vec<Name>, ChangeRefused> {
    let family = member_family(view, class, MemberKind::Method, name);
    if !family.complete {
        return Err(ChangeRefused::because(format!(
            "`{name}()` belongs to a class with too many others below it to check them all."
        )));
    }
    let elsewhere = family.declarers.iter().find(|declarer| {
        !view
            .member_location(declarer.as_str(), MemberKind::Method, name)
            .is_some_and(|location| is_own(location.file))
    });
    match elsewhere {
        Some(declarer) => Err(ChangeRefused::because(format!(
            "`{name}()` is also declared by `{}`, which is not in this project's own code.",
            short(declarer.as_str())
        ))),
        None => Ok(family.declarers),
    }
}

fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    match count {
        1 => one,
        _ => many,
    }
}

fn short(name: &str) -> &str {
    phrost_model::short_name(name)
}

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}
