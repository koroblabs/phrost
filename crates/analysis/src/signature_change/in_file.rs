//! What one file has to change: the signatures it declares and the calls it makes.

use phrost_model::{FileId, Name, TextRange};
use phrost_view::{
    IndexView, MemberAccessOutcome, MemberKind,
    signature_sites::{Effect, SignatureSite, WrittenArgument, WrittenCall},
};

use super::{
    CONSTRUCTOR, ParameterEdit,
    pieces::{Piece, as_edits, traded, without},
    plan::{ChangePlan, ChangeRefused},
    tags, trades_places,
};
use crate::{ReferenceTarget, TextEdit, actions::names::ClassNames, references::references_in};

/// How many classes below one that writes `new static(...)` are looked at.
const MOST_SUBTYPES: usize = 200;

/// One file's part of a change.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FileChange {
    pub file: FileId,
    pub edits: Vec<TextEdit>,
    /// Calls that run the declaration, changed or not.
    pub(super) calls: usize,
    /// Calls to the name on a receiver of no known class.
    pub(super) unseen: usize,
    /// Places an optional parameter is added to a method that is handed over as a callable.
    pub(super) handed: usize,
    /// Arguments gone that called something.
    pub(super) dropped: usize,
    /// Whether a call names one of the parameters, before the change or after it.
    pub(super) labelled: bool,
    /// A declaration that calls one of the parameters something else.
    pub(super) named_otherwise: Option<(FileId, TextRange)>,
}

impl ChangePlan {
    /// What the file `view` is of has to change. `None` for a view of no file.
    pub fn in_file(&self, view: &IndexView<'_>) -> Result<Option<FileChange>, ChangeRefused> {
        let (Some(file), Some(text)) = (view.current_file_id(), view.current_text()) else {
            return Ok(None);
        };
        let mut writing = Writing {
            plan: self,
            view,
            pieces: Vec::new(),
            gone: Vec::new(),
            names: None,
            out: FileChange {
                file,
                edits: Vec::new(),
                calls: 0,
                unseen: 0,
                handed: 0,
                dropped: 0,
                labelled: false,
                named_otherwise: None,
            },
        };
        let declared: Vec<SignatureSite> = view
            .signatures_of(&self.change.callable)
            .into_iter()
            .filter(|site| match &site.container {
                Some(class) => self.declarers.contains(class),
                None => {
                    self.declarers.is_empty() && site.callable.as_str() == &*self.change.callable
                }
            })
            .collect();
        writing.calls(&declared)?;
        for site in &declared {
            writing.signature(site)?;
        }
        if self.is_constructor() && !self.change.leaves_calls() {
            self.late_constructions_in(view)?;
        }
        writing.import();
        let mut out = writing.out;
        out.edits = as_edits(text, &writing.pieces);
        Ok(Some(out))
    }

    /// Refuses where a `new static(...)` in this file runs the constructor for one class and
    /// another constructor for the next: its arguments cannot suit both.
    pub fn late_constructions_in(&self, view: &IndexView<'_>) -> Result<(), ChangeRefused> {
        let Some(owner) = self.declarers.first() else {
            return Ok(());
        };
        let declared_by = |class: &str, method: &str| {
            view.member_location(class, MemberKind::Method, method)
                .and_then(|location| location.container)
        };
        for late in view.late_constructions() {
            let runs_it = declared_by(late.class.as_str(), CONSTRUCTOR).as_ref() == Some(owner);
            let inherited_by = |class: &Name| {
                *class != late.class
                    && declared_by(class.as_str(), late.method.as_str()).as_ref()
                        == Some(&late.class)
            };
            let clashes = match runs_it {
                false => inherited_by(owner),
                true => self.has_another_constructor_below(view, &late.class, inherited_by),
            };
            if clashes {
                return Err(ChangeRefused::here(
                    view,
                    late.at,
                    "This `new static(...)` runs the constructor of whichever class it is called \
                     on, and they do not all take the same arguments.",
                ));
            }
        }
        Ok(())
    }

    /// Whether some class below `class` inherits the method and has a constructor of its own. A
    /// hierarchy too large to walk counts as having one.
    fn has_another_constructor_below(
        &self,
        view: &IndexView<'_>,
        class: &Name,
        inherits: impl Fn(&Name) -> bool,
    ) -> bool {
        let mut walked: Vec<Name> = vec![class.clone()];
        let mut level = walked.clone();
        while !level.is_empty() {
            let mut next = view.implementers_of_any(&level, MOST_SUBTYPES);
            next.retain(|below| !walked.contains(below));
            if next.iter().any(|below| {
                view.declares_member(below.as_str(), MemberKind::Method, CONSTRUCTOR)
                    && inherits(below)
            }) {
                return true;
            }
            walked.extend(next.iter().cloned());
            if walked.len() > MOST_SUBTYPES {
                return true;
            }
            level = next;
        }
        false
    }
}

pub(super) struct Writing<'a, 'v> {
    pub(super) plan: &'a ChangePlan,
    pub(super) view: &'a IndexView<'v>,
    pub(super) pieces: Vec<Piece>,
    /// Arguments that go, where a use of the parameter goes with them.
    gone: Vec<TextRange>,
    /// The classes an added parameter names, as this file writes them.
    pub(super) names: Option<ClassNames<'a, 'v>>,
    pub(super) out: FileChange,
}

impl Writing<'_, '_> {
    pub(super) fn refuse<T>(
        &self,
        at: TextRange,
        why: impl Into<String>,
    ) -> Result<T, ChangeRefused> {
        Err(ChangeRefused::here(self.view, at, why))
    }

    fn calls(&mut self, declared: &[SignatureSite]) -> Result<(), ChangeRefused> {
        let plan = self.plan;
        let calls = self.view.written_calls();
        let reached = references_in(self.view, &plan.target);
        let imports = match &plan.target {
            ReferenceTarget::Function(fqn) => self.view.function_imports_of(fqn.as_str()),
            _ => Vec::new(),
        };
        for &at in &reached {
            if let Some(call) = calls.iter().find(|call| call.callee == at) {
                self.out.calls += 1;
                self.call(call)?;
                continue;
            }
            let names_it_only = declared.iter().any(|site| site.name_range == at)
                || imports.contains(&at)
                || self.view.is_in_a_comment(at.start());
            if !names_it_only && plan.change.leaves_calls() {
                self.out.handed += 1;
            } else if !names_it_only {
                return self.refuse(
                    at,
                    format!(
                        "`{}()` is handed over here rather than called, and what calls it then \
                         cannot be seen.",
                        plan.name()
                    ),
                );
            }
        }
        if !plan.declarers.is_empty() && !plan.is_constructor() {
            self.out.unseen = self
                .view
                .member_accesses_named(plan.name(), MemberKind::Method)
                .iter()
                .filter(|access| !reached.contains(&access.range))
                .filter(|access| {
                    matches!(
                        access.outcome,
                        MemberAccessOutcome::UnknownReceiver
                            | MemberAccessOutcome::UnknownClass { .. }
                            | MemberAccessOutcome::IncompleteHierarchy { .. }
                    )
                })
                .count();
        }
        Ok(())
    }

    fn call(&mut self, call: &WrittenCall) -> Result<(), ChangeRefused> {
        let plan = self.plan;
        let at = plan.change.at;
        let last = match &plan.change.edit {
            ParameterEdit::Remove => at,
            ParameterEdit::MoveRight => at + 1,
            ParameterEdit::Add(added) => return self.pass(call, added),
        };
        let arguments = &call.arguments;
        if arguments
            .iter()
            .take(last + 1)
            .any(|argument| argument.spread)
        {
            return self.refuse(
                call.callee,
                "This call spreads an array over the parameters that change.",
            );
        }
        let positional = |index: usize| {
            arguments
                .get(index)
                .filter(|argument| argument.label.is_none())
        };
        let labels = |name: &str| {
            arguments.iter().position(|argument| {
                argument
                    .label
                    .as_ref()
                    .is_some_and(|label| label.as_str() == name)
            })
        };
        self.out.labelled |= labels(&plan.first).is_some()
            || plan
                .second
                .as_ref()
                .is_some_and(|name| labels(name.as_str()).is_some());

        if plan.change.edit == ParameterEdit::Remove {
            let index = match positional(at) {
                Some(_) => Some(at),
                None => labels(&plan.first),
            };
            return match index {
                Some(index) => self.drop_argument(arguments, index),
                None => Ok(()),
            };
        }
        match (positional(at), positional(at + 1)) {
            (Some(first), Some(second)) => {
                if [first, second]
                    .iter()
                    .any(|argument| argument.effect == Effect::Writes)
                {
                    return self.refuse(
                        call.callee,
                        "An argument here writes a variable, and the order they are evaluated in \
                         would change.",
                    );
                }
                self.trade(first.range, second.range)?;
            }
            // Its place is the other's now, so it has to say which it is.
            (Some(first), None) => {
                if !plan.may_label {
                    return self.refuse(
                        call.callee,
                        "This call leaves the second of the two out, and without named arguments \
                         (PHP 8.0) it cannot leave out the first.",
                    );
                }
                self.out.labelled = true;
                self.pieces.push(Piece::Insert {
                    at: first.range.start(),
                    text: format!("{}: ", plan.first),
                });
            }
            _ => {}
        }
        Ok(())
    }

    fn trade(&mut self, first: TextRange, second: TextRange) -> Result<(), ChangeRefused> {
        match traded(self.view, first, second) {
            Some(pieces) => self.pieces.extend(pieces),
            None => return self.refuse(first, "These two cannot trade places."),
        }
        Ok(())
    }

    fn drop_argument(
        &mut self,
        arguments: &[WrittenArgument],
        index: usize,
    ) -> Result<(), ChangeRefused> {
        let argument = &arguments[index];
        match argument.effect {
            Effect::Nothing => {}
            Effect::Calls => self.out.dropped += 1,
            Effect::Writes => {
                return self.refuse(
                    argument.range,
                    "This argument does more than give a value, and would go with the parameter.",
                );
            }
        }
        let ranges: Vec<TextRange> = arguments.iter().map(|argument| argument.range).collect();
        let Some(cut) = without(self.view, &ranges, index) else {
            return self.refuse(argument.range, "This argument cannot be removed.");
        };
        self.pieces.push(Piece::Cut(cut));
        self.gone.push(argument.range);
        Ok(())
    }

    fn signature(&mut self, site: &SignatureSite) -> Result<(), ChangeRefused> {
        let plan = self.plan;
        let at = plan.change.at;
        if site.reads_own_arguments {
            return self.refuse(
                site.name_range,
                "This body reads its arguments by position, with `func_get_args()`.",
            );
        }
        if let Some(attribute) = site.attributes.first() {
            return self.refuse(
                site.name_range,
                format!("`#[{attribute}]` hands this method to something that calls it."),
            );
        }
        if site.of_an_attribute && plan.is_constructor() {
            return self.refuse(
                site.name_range,
                "This is an attribute's constructor, and what is written in `#[...]` is not \
                 changed with it.",
            );
        }
        if let ParameterEdit::Add(added) = &plan.change.edit {
            return self.declare(site, added);
        }
        let Some(parameter) = site
            .parameters
            .get(at)
            .filter(|parameter| !parameter.is_variadic)
        else {
            return self.refuse(
                site.name_range,
                "This declaration of the method takes different parameters.",
            );
        };
        if *parameter.name.as_str() != *plan.first {
            self.out.named_otherwise = Some((self.out.file, parameter.name_range));
        }
        let ranges: Vec<TextRange> = site.parameters.iter().map(|one| one.range).collect();
        match &plan.change.edit {
            ParameterEdit::Add(_) => {}
            ParameterEdit::Remove => {
                let used = match self.view.uses_of_parameter(parameter) {
                    Some(uses) => uses
                        .into_iter()
                        .find(|used| !self.gone.iter().any(|gone| gone.contains_range(*used))),
                    None => Some(parameter.name_range),
                };
                if let Some(used) = used {
                    return self.refuse(used, format!("`${}` is used here.", parameter.name));
                }
                if let Some(docblock) = &site.docblock {
                    if tags::is_read_elsewhere(docblock, parameter.name.as_str()) {
                        return self.refuse(
                            docblock.range,
                            format!(
                                "This docblock describes the result by `${}`.",
                                parameter.name
                            ),
                        );
                    }
                    self.pieces
                        .extend(tags::removed(self.view, docblock, parameter.name.as_str()));
                }
                let Some(cut) = without(self.view, &ranges, at) else {
                    return self.refuse(parameter.range, "This parameter cannot be removed.");
                };
                self.pieces.push(Piece::Cut(cut));
            }
            ParameterEdit::MoveRight => {
                if !trades_places(site, at) {
                    return self.refuse(
                        site.name_range,
                        "The two parameters cannot trade places in this declaration.",
                    );
                }
                let second = &site.parameters[at + 1];
                if Some(&second.name) != plan.second.as_ref() {
                    self.out.named_otherwise = Some((self.out.file, second.name_range));
                }
                self.trade(parameter.range, second.range)?;
                if let Some(docblock) = &site.docblock {
                    self.pieces.extend(tags::traded(
                        docblock,
                        parameter.name.as_str(),
                        second.name.as_str(),
                    ));
                }
            }
        }
        Ok(())
    }
}
