//! A method's code standing where the calls to it do, and the method gone.
//!
//! Two halves for two files. [`InlinableMethod`] is what the declaring file says: the body as
//! text, with a [`Hole`] everywhere the text means something only there -- a parameter, `$this`, a
//! local, a class by the name this file gives it. [`CallPlace`] is what a calling file says about
//! one call: what it passes, what stands around it, which names are taken. Putting the one into
//! the other is the feature layer's.

mod hidden;
mod method;
mod place;
mod slot;

use phrost_hir::{ImportKind, NameAnchor};
use phrost_model::{Name, RelativeTy, TextRange, TextSize, Visibility};

pub use self::{
    place::{CallPlace, CallStatement, CalledOn, PassedArgument, PassedValue, Taken},
    slot::{Shape, Slot},
};
pub use phrost_body::{ArgumentEffect as Effect, Reached};

/// A member that only some places may reach.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hidden {
    pub name: Name,
    pub visibility: Visibility,
    /// Whether it is only the writing that is held back: `private(set)`, or `readonly`.
    pub only_written: bool,
}

/// A method or a function whose code could stand somewhere else.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InlinableMethod {
    /// Everything between the braces but the blank at either end.
    pub code: Fragment,
    /// The value of the one `return`, where that is all the body is.
    pub value: Option<ReturnedValue>,
    pub hands_back: HandsBack,
    pub parameters: Vec<InlinedParameter>,
    /// Its own variables, the parameters left out.
    pub locals: Vec<Name>,
    /// Variables a closure inside it has for itself.
    pub names_inside: Vec<Name>,
    /// How many statements it is.
    pub statements: usize,
    /// How `$this` is used, as a parameter would be.
    pub this: Vec<UsedAt>,
    /// The first member it reaches that a class outside its own cannot.
    pub hidden: Option<Hidden>,
    /// Something that means another thing in another class -- `__CLASS__` -- and in another file.
    pub of_its_class: Option<Box<str>>,
    pub of_its_file: Option<Box<str>>,
    /// The declared type, where returning may have converted the value to it.
    pub converts_to: Option<&'static str>,
    /// The declaration with its docblock, and the blank line that goes with it.
    pub declaration: TextRange,
}

/// A piece of the declaring file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Fragment {
    pub range: TextRange,
    pub text: Box<str>,
    /// In source order, by where they are in the file.
    pub holes: Vec<Hole>,
    /// Where each line's indentation is, those inside a string left out.
    pub margins: Vec<TextRange>,
}

impl Fragment {
    /// The code at a range of the file inside this one.
    pub fn slice(&self, range: TextRange) -> &str {
        let from = usize::from(range.start().max(self.range.start()) - self.range.start());
        let to = usize::from(range.end().max(self.range.start()) - self.range.start());
        self.text.get(from..to).unwrap_or_default()
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hole {
    pub range: TextRange,
    pub slot: Slot,
    pub of: HoleOf,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum HoleOf {
    Parameter(usize),
    This,
    Local(Name),
    Relative(RelativeTy),
    /// A class, function or constant by its written name, and what that is.
    Named {
        path: Name,
        anchor: NameAnchor,
        kind: ImportKind,
        fqn: Option<Name>,
    },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReturnedValue {
    pub range: TextRange,
    pub shape: Shape,
    pub effect: Effect,
    /// Whether a reference to it would be one to something that stays.
    pub is_a_place: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum HandsBack {
    Nothing,
    /// Its last statement returns `value`, which is the local of that name where it is just one.
    AtTheEnd {
        statement: TextRange,
        value: TextRange,
        effect: Effect,
        variable: Option<Name>,
    },
    /// In several places.
    Anywhere,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InlinedParameter {
    pub name: Name,
    pub uses: Vec<UsedAt>,
    pub is_changed: bool,
    /// The default as written, and whether it says the same everywhere.
    pub default: Option<(Box<str>, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UsedAt {
    pub at: TextSize,
    pub reached: Reached,
}

/// Why a method's code can stand nowhere else.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NotInlinable {
    pub why: &'static str,
    pub at: TextRange,
}
