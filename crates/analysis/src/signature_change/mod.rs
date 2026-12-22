//! Changing a signature with everything that calls it: a parameter removed, or moved past the one
//! beside it, or one more added for an argument some call already passes.
//!
//! Two halves, because a menu is computed at every rest of the cursor and a project is not swept
//! there. [`signature_changes`] says what could be asked for, from the one signature under the
//! cursor. Once it is asked for, a [`ChangePlan`] is made, every file that may hold a call answers
//! for itself, and the plan puts the answers together.
//!
//! # All of it or a sentence
//!
//! An argument list one parameter out of step is a call that runs and means something else, and
//! PHP says nothing about it. So whatever shows a call this cannot rewrite -- the method handed
//! over as a callable, a route naming it, an attribute that hands it to a framework, `...$rest`
//! over the very parameter -- refuses the whole change and names the place. A receiver nobody
//! knows the class of is the one thing let through and told about: `->get(` on such a value says
//! nothing about *this* `get`, and refusing for it would refuse nearly everything.

mod added;
mod in_file;
mod pieces;
mod plan;
mod tags;

pub use self::{
    added::{AddedParameter, undeclared_arguments},
    in_file::FileChange,
    plan::ChangePlan,
};

use phrost_model::{FileId, Name, TextRange};
use phrost_view::{
    IndexView, MemberAccessOutcome, MemberKind,
    signature_sites::{ParameterSite, SignatureSite, WrittenCall},
};

use crate::references::family::declared_above;

/// One change to one signature, by what it is called rather than by where it is: a client hands it
/// back after the buffer may have moved on.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignatureChange {
    /// The class declaring the method, `None` for a free function.
    pub container: Option<Box<str>>,
    pub callable: Box<str>,
    /// Which parameter, counted from zero, and what it was called when this was offered -- or is to
    /// be called, for one that is not there yet.
    pub at: usize,
    pub parameter: Box<str>,
    pub edit: ParameterEdit,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ParameterEdit {
    Remove,
    /// Trades places with the parameter after it.
    MoveRight,
    /// Added after the last one, where a call already passes an argument for it.
    Add(AddedParameter),
}

/// PHP's own name for the method a `new` runs.
const CONSTRUCTOR: &str = "__construct";

/// What could be done to the parameter `at` is on, with the title a menu shows. `is_own` says
/// whether a file is this project's to edit.
pub fn signature_changes(
    view: &IndexView<'_>,
    at: TextRange,
    is_own: &dyn Fn(FileId) -> bool,
) -> Vec<(String, SignatureChange)> {
    let Some((site, index)) = view.signature_at(at) else {
        return Vec::new();
    };
    // PHP calls every other magic method itself, and with arguments of its own choosing.
    if !can_change(&site) {
        return Vec::new();
    }
    let contract = contract_of(view, &site);
    if declared_elsewhere(view, &contract, site.callable.as_str(), is_own).is_some() {
        return Vec::new();
    }
    let change = |at: usize, edit| SignatureChange {
        container: site.container.as_ref().map(|class| class.as_str().into()),
        callable: site.callable.as_str().into(),
        at,
        parameter: site.parameters[at].name.as_str().into(),
        edit,
    };
    let name = |at: usize| site.parameters[at].name.as_str();
    let mut out = Vec::new();
    let parameter = &site.parameters[index];
    // Not from an implementation, whose unused parameter is nearly always one the contract has for
    // the others: tried on 63 of them in one Laravel application, every one was refused.
    let starts_the_contract = contract.len() <= 1;
    if starts_the_contract && !parameter.is_variadic && may_be_unused(view, &site, parameter) {
        out.push((
            format!("Remove parameter ${} and its arguments", name(index)),
            change(index, ParameterEdit::Remove),
        ));
    }
    if index > 0 && trades_places(&site, index - 1) {
        out.push((
            format!(
                "Move parameter ${} before ${}",
                name(index),
                name(index - 1)
            ),
            change(index - 1, ParameterEdit::MoveRight),
        ));
    }
    if trades_places(&site, index) {
        out.push((
            format!("Move parameter ${} after ${}", name(index), name(index + 1)),
            change(index, ParameterEdit::MoveRight),
        ));
    }
    out
}

fn can_change(site: &SignatureSite) -> bool {
    let magic = site.container.is_some() && site.callable.as_str().starts_with("__");
    !magic || site.callable.as_str().eq_ignore_ascii_case(CONSTRUCTOR)
}

/// The classes whose declarations of the method this one answers to, itself first. A constructor is
/// each class's own.
fn contract_of(view: &IndexView<'_>, site: &SignatureSite) -> Vec<Name> {
    match &site.container {
        Some(class) if !site.callable.as_str().eq_ignore_ascii_case(CONSTRUCTOR) => {
            declared_above(view, class, MemberKind::Method, site.callable.as_str())
        }
        _ => Vec::new(),
    }
}

/// One of those that is not in the project's own code: the signature is that class's to change.
fn declared_elsewhere<'a>(
    view: &IndexView<'_>,
    contract: &'a [Name],
    name: &str,
    is_own: &dyn Fn(FileId) -> bool,
) -> Option<&'a Name> {
    contract.iter().find(|declarer| {
        !view
            .member_location(declarer.as_str(), MemberKind::Method, name)
            .is_some_and(|location| is_own(location.file))
    })
}

/// Whether the parameter at `at` and the one after it can be written the other way about: a
/// variadic is last, and an optional one before a required one is not optional.
fn trades_places(site: &SignatureSite, at: usize) -> bool {
    match (site.parameters.get(at), site.parameters.get(at + 1)) {
        (Some(first), Some(second)) => {
            !first.is_variadic && !second.is_variadic && (first.has_default || !second.has_default)
        }
        _ => false,
    }
}

/// Whether nothing in the body uses the parameter, apart from handing it on to the method itself --
/// a call the change rewrites as well.
fn may_be_unused(view: &IndexView<'_>, site: &SignatureSite, parameter: &ParameterSite) -> bool {
    let Some(uses) = view.uses_of_parameter(parameter) else {
        return false;
    };
    // A parent's constructor is another signature, and one handed `$x` uses it.
    if uses.is_empty() || site.callable.as_str().eq_ignore_ascii_case(CONSTRUCTOR) {
        return uses.is_empty();
    }
    let name = phrost_model::short_name(site.callable.as_str());
    let calls: Vec<WrittenCall> = view
        .written_calls()
        .into_iter()
        .filter(|call| {
            view.text_in(call.callee)
                .is_some_and(|callee| phrost_model::short_name(callee).eq_ignore_ascii_case(name))
        })
        .collect();
    let hands_on = |used: &TextRange| {
        calls.iter().find(|call| {
            let mut arguments = call.arguments.iter();
            arguments.any(|argument| argument.range.contains_range(*used))
        })
    };
    let Some(handed) = uses.iter().map(hands_on).collect::<Option<Vec<_>>>() else {
        return false;
    };
    let Some(class) = &site.container else {
        return true;
    };
    // By what the call reaches and not by its name: `$this->inner->load($id)` in a `load($id)` is
    // most often another class's.
    let reached = view.member_accesses_named(name, MemberKind::Method);
    handed.iter().all(|call| {
        reached.iter().any(|access| {
            call.callee.contains_range(access.range)
                && matches!(
                    &access.outcome,
                    MemberAccessOutcome::Resolved { class: on }
                        if declared_above(view, on, MemberKind::Method, name).contains(class)
                )
        })
    })
}
