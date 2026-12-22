//! A parameter added for an argument some call already passes.
//!
//! There is no box to type a value into: a menu is all an editor gives a server. So the value is
//! the one a person has just written, in the call that made them want the parameter. It becomes the
//! parameter's default, or is written into every other call; and where it means something only at
//! the call it is in -- `$locale`, `$this->now()` -- the parameter is optional and null.
//!
//! A call written inside the method itself passes on what it was given rather than the value:
//! `parent::find($id)` in an override, `$this->inner->find($id)` in a decorator and
//! `$this->walk($child)` in a walk would each lose it, and nothing would say so.

use phrost_model::{FileId, TextRange};
use phrost_view::{
    IndexView,
    signature_sites::{SignatureSite, WrittenCall},
    undeclared_argument::{UndeclaredArgument, WrittenPart},
};

use super::{
    CONSTRUCTOR, ParameterEdit, SignatureChange, declared_elsewhere,
    in_file::Writing,
    pieces::{Piece, appended},
    plan::ChangeRefused,
};
use crate::{
    actions::{doc_tags::tag_edits, names::ClassNames, prose::param_prose},
    references::family::declared_above,
    stub::null_as_written,
    variable_names::{camel, is_a_name, named_for, without_its_verb},
};

/// What a new parameter says and what fills it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AddedParameter {
    /// Its type, where the argument settles one.
    pub hint: Option<WrittenPart>,
    pub nullable: bool,
    /// `None` for null.
    pub value: Option<Vec<WrittenPart>>,
    /// Whether every call passes the value, rather than the parameter having it as a default.
    pub is_passed: bool,
}

impl SignatureChange {
    /// Whether every call goes on meaning what it did without being touched.
    pub(super) fn leaves_calls(&self) -> bool {
        matches!(&self.edit, ParameterEdit::Add(added) if !added.is_passed)
    }
}

impl AddedParameter {
    /// The declaration, with each class written by `class`.
    fn declared(&self, name: &str, null: &str, mut class: impl FnMut(&str) -> String) -> String {
        let hint = match &self.hint {
            None => String::new(),
            Some(hint) => {
                let nullable = if self.nullable { "?" } else { "" };
                format!(
                    "{nullable}{} ",
                    written(std::slice::from_ref(hint), &mut class)
                )
            }
        };
        match self.is_passed {
            true => format!("{hint}${name}"),
            false => format!("{hint}${name} = {}", self.valued(null, class)),
        }
    }

    fn valued(&self, null: &str, mut class: impl FnMut(&str) -> String) -> String {
        self.value
            .as_ref()
            .map_or_else(|| null.to_owned(), |value| written(value, &mut class))
    }
}

fn written(parts: &[WrittenPart], class: &mut impl FnMut(&str) -> String) -> String {
    parts
        .iter()
        .map(|part| match part {
            WrittenPart::Text(text) => text.to_string(),
            WrittenPart::Class(fqn) => class(fqn),
        })
        .collect()
}

/// The parameters a call at `at` could have added for its first argument the callee has none for,
/// with the file each change starts from. `is_own` says whether a file is this project's to edit.
pub fn undeclared_arguments(
    view: &IndexView<'_>,
    at: TextRange,
    is_own: &dyn Fn(FileId) -> bool,
) -> Vec<(String, FileId, SignatureChange)> {
    let Some(found) = view.undeclared_argument(at) else {
        return Vec::new();
    };
    let callable = found.callable.as_str();
    let is_constructor = found.container.is_some() && callable.eq_ignore_ascii_case(CONSTRUCTOR);
    if !is_own(found.file) || (callable.starts_with("__") && !is_constructor) {
        return Vec::new();
    }
    if let Some(class) = &found.container
        && !is_constructor
    {
        let contract = declared_above(view, class, phrost_view::MemberKind::Method, callable);
        if declared_elsewhere(view, &contract, callable, is_own).is_some() {
            return Vec::new();
        }
    }

    let name = name_for(view, &found);
    let called = match (&found.container, is_constructor) {
        (Some(class), true) => format!(
            "{}::__construct()",
            phrost_model::short_name(class.as_str())
        ),
        _ => format!("{}()", phrost_model::short_name(callable)),
    };
    let short = |fqn: &str| phrost_model::short_name(fqn).to_owned();
    let null = null_as_written(view);
    let offered = |added: AddedParameter| {
        let declared = added.declared(&name, null, short);
        let title = match added.is_passed {
            true => format!(
                "Add parameter {declared} to {called} and pass {} in every other call",
                added.valued(null, short)
            ),
            false => format!("Add parameter {declared} to {called}"),
        };
        let change = SignatureChange {
            container: found.container.as_ref().map(|class| class.as_str().into()),
            callable: callable.into(),
            at: found.declared.len(),
            parameter: name.as_str().into(),
            edit: ParameterEdit::Add(added),
        };
        (title, found.file, change)
    };
    let mut out = vec![offered(AddedParameter {
        hint: found.hint.clone(),
        nullable: found.nullable || found.value.is_none(),
        value: found.value.clone(),
        is_passed: false,
    })];
    // PHP does not let a call leave out a parameter with a required one after it.
    if found.value.is_some() && !found.after_an_optional {
        out.push(offered(AddedParameter {
            hint: found.hint.clone(),
            nullable: found.nullable,
            value: found.value.clone(),
            is_passed: true,
        }));
    }
    out
}

/// What to call the parameter: as the argument is called, or after its class.
fn name_for(view: &IndexView<'_>, found: &UndeclaredArgument) -> String {
    let text = view.text_in(found.argument).unwrap_or_default();
    let call = text.strip_suffix("()").unwrap_or(text);
    let last = call
        .rsplit("->")
        .next()
        .unwrap_or_default()
        .trim_start_matches('$');
    let is_a_path = call.starts_with('$') && is_a_name(last);
    let named = match call.rsplit_once("::") {
        _ if is_a_path && last != "this" => without_its_verb(last),
        // A case is one of what its class is; `Limits::PER_PAGE` is not a limits.
        Some((_, constant)) if found.hint_is_a_kind() && is_a_name(constant) => {
            Some(camel(constant))
        }
        _ => None,
    };
    let class = match &found.hint {
        Some(WrittenPart::Class(class)) => named_for(class),
        _ => None,
    };
    let base = named
        .filter(|name| is_a_name(name) && !phrost_model::SUPERGLOBALS.contains(&name.as_str()))
        .or(class)
        .unwrap_or_else(|| format!("arg{}", found.declared.len() + 1));
    std::iter::once(base.clone())
        .chain((2..).map(|nth| format!("{base}{nth}")))
        .find(|name| !found.declared.iter().any(|taken| taken.as_str() == name))
        .unwrap_or_default()
}

impl<'a> Writing<'a, '_> {
    /// The new parameter in one declaration.
    pub(super) fn declare(
        &mut self,
        site: &SignatureSite,
        added: &AddedParameter,
    ) -> Result<(), ChangeRefused> {
        let name = self.plan.first.clone();
        let last = site.parameters.last();
        if site.parameters.len() != self.plan.change.at
            || last.is_some_and(|last| last.is_variadic || (added.is_passed && last.has_default))
        {
            return self.refuse(
                site.name_range,
                "This declaration of the method takes different parameters.",
            );
        }
        let taken = site
            .parameters
            .iter()
            .find(|parameter| parameter.name.as_str() == &*name)
            .map(|parameter| parameter.name_range)
            .or_else(|| self.view.variable_uses(site, &name).first().copied());
        if let Some(taken) = taken {
            return self.refuse(taken, format!("`${name}` is already used here."));
        }

        let null = null_as_written(self.view);
        let declared = added.declared(&name, null, |class| self.class(site.name_range, class));
        let ranges: Vec<TextRange> = site.parameters.iter().map(|one| one.range).collect();
        self.append(&ranges, site.name_range, &declared)?;

        // Its own tag, where every other parameter has one -- or, with no other, the result does.
        let Some(docblock) = &site.docblock else {
            return Ok(());
        };
        let documented = match site.parameters.len() {
            0 => docblock.text.contains("@return"),
            all => docblock.text.matches("@param").count() >= all,
        };
        if !documented {
            return Ok(());
        }
        let drupal = self.view.house_style() == Some("drupal");
        let ty = match &added.hint {
            None => "mixed".to_owned(),
            Some(hint) => {
                let hint = std::slice::from_ref(hint);
                let nullable = if added.nullable { "|null" } else { "" };
                let ty = written(hint, &mut |class| match drupal {
                    true => format!("\\{class}"),
                    false => self.class(site.name_range, class),
                });
                format!("{ty}{nullable}")
            }
        };
        let tag = (format!("{ty} ${name}"), param_prose(&name));
        if let Some(edits) = tag_edits(self.view, docblock, &[("param", vec![tag])]) {
            self.pieces
                .extend(edits.into_iter().map(|edit| Piece::Insert {
                    at: edit.range.start(),
                    text: edit.text,
                }));
        }
        Ok(())
    }

    /// The new parameter's argument in one call.
    pub(super) fn pass(
        &mut self,
        call: &WrittenCall,
        added: &AddedParameter,
    ) -> Result<(), ChangeRefused> {
        let plan = self.plan;
        let name = &plan.first;
        let from = call.callee.start();
        let inside = self.declaration_around(call);
        if inside.is_none() && !added.is_passed {
            return Ok(());
        }
        let arguments = &call.arguments;
        if let Some(spread) = arguments.iter().find(|argument| argument.spread) {
            return self.refuse(
                spread.range,
                "This call spreads an array, which may already hold what the new parameter takes.",
            );
        }
        if arguments.len() > plan.change.at {
            return Ok(());
        }
        let value = match inside {
            None => {
                let null = null_as_written(self.view);
                added.valued(null, |class| self.class(call.callee, class))
            }
            Some(declared) => {
                let hidden = self.view.is_in_a_closure_of(declared, from)
                    || !self.view.local_occurrences(from, name).is_empty();
                if hidden {
                    return self.refuse(
                        call.callee,
                        format!(
                            "This call has to pass `${name}` on, and the closure it is in does \
                             not see it."
                        ),
                    );
                }
                format!("${name}")
            }
        };
        // Past an argument left out, or one that says which it is, it has to say so too.
        let has_to_say = arguments.len() < plan.change.at
            || arguments.iter().any(|argument| argument.label.is_some());
        let value = match has_to_say {
            false => value,
            true if plan.may_label => {
                self.out.labelled = true;
                format!("{name}: {value}")
            }
            true => {
                return self.refuse(
                    call.callee,
                    "This call leaves an optional argument out, and without named arguments (PHP \
                     8.0) nothing can be passed after it.",
                );
            }
        };
        let ranges: Vec<TextRange> = arguments.iter().map(|argument| argument.range).collect();
        self.append(&ranges, call.callee, &value)
    }

    /// The declaration being changed that `call` is written in, by its name. A constructor builds
    /// another object, which has a value of its own.
    fn declaration_around(&self, call: &WrittenCall) -> Option<TextRange> {
        let plan = self.plan;
        let around = self.view.enclosing_declaration(call.callee.start())?;
        let is_one = match &around.container {
            Some(class) => {
                around.fqn.as_str().eq_ignore_ascii_case(plan.name())
                    && plan.declarers.contains(class)
            }
            None => plan.declarers.is_empty() && *around.fqn.as_str() == *plan.change.callable,
        };
        (is_one && !plan.is_constructor()).then_some(around.name_range)
    }

    fn append(
        &mut self,
        items: &[TextRange],
        after: TextRange,
        text: &str,
    ) -> Result<(), ChangeRefused> {
        match appended(self.view, items, after.end(), text) {
            Some(pieces) => self.pieces.extend(pieces),
            None => return self.refuse(after, "Nothing can be added to this list."),
        }
        Ok(())
    }

    /// `class` as this file names it, imported if it has to be.
    fn class(&mut self, near: TextRange, class: &str) -> String {
        let view = self.view;
        self.names
            .get_or_insert_with(|| ClassNames::at(view, near.start()))
            .written(class)
    }

    /// The `use` lines the classes took.
    pub(super) fn import(&mut self) {
        let imports = self.names.take().map(ClassNames::into_imports);
        let imports = phrost_view::ImportEdit::joined(imports.into_iter().flatten());
        self.pieces
            .extend(imports.into_iter().map(|import| Piece::Insert {
                at: import.at,
                text: import.text,
            }));
    }
}
