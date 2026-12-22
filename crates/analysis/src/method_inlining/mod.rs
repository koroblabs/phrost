//! Inlining a method: its code where every call to it stands, and the method gone.
//!
//! The shape of [`signature_change`](crate::signature_change): the menu says it could be asked
//! for, and the edit is a pass over the project made once it is. All of it or a sentence, for the
//! same reason -- one call that could not be rewritten is a call to a method that is not there.
//!
//! # What it may not change
//!
//! A call evaluates its arguments first, once each and in order, and only then runs the body.
//! Written in place, an argument is evaluated where the parameter was read: as many times as it
//! was, and after whatever ran before. So an argument goes straight in only where nobody could
//! tell, and is otherwise given a variable of its own above -- for which there has to be room, the
//! call being a statement of a block. Where there is none, the change is refused and the call named.
//!
//! What is *not* kept is a scalar declaration's conversion: `f("5")` into `int $x` made it `5`. A
//! declared return type is told about where the value may be something else.

mod fills;
mod in_file;
mod plan;
mod statements;
mod written;

pub use self::{in_file::InlinedIn, plan::InlinePlan};

use phrost_model::{FileId, TextRange};
use phrost_view::{IndexView, MemberKind};

use crate::references::family::declared_above;

/// A method to inline, by name: a client hands it back after the buffer may have moved on.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MethodInlining {
    /// The class declaring it, `None` for a free function.
    pub container: Option<Box<str>>,
    pub callable: Box<str>,
}

/// The method named at `at`, where its code could stand in for a call to it, with the title a menu
/// shows. `is_own` says whether a file is this project's to edit.
pub fn method_inlining(
    view: &IndexView<'_>,
    at: TextRange,
    is_own: &dyn Fn(FileId) -> bool,
) -> Option<(String, MethodInlining)> {
    let (container, callable) = view.inlinable_name_at(at)?;
    let name = phrost_model::short_name(callable.as_str());
    if container.is_some() && name.starts_with("__") {
        return None;
    }
    if let Some(class) = &container
        && declared_above(view, class, MemberKind::Method, name).len() > 1
    {
        return None;
    }
    let asked = MethodInlining {
        container: container.map(|class| class.as_str().into()),
        callable: callable.as_str().into(),
    };
    InlinePlan::new(view, asked.clone(), is_own).ok()?;
    Some((format!("Inline {name}() everywhere and remove it"), asked))
}
