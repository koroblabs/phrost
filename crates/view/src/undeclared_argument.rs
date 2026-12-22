//! An argument a call passes and its callee has no parameter for, read as the parameter it asks for.
//!
//! PHP drops such an argument without a word, so a call written this way is often the first line of
//! a change: the call says what it wants to pass, and the signature has yet to take it. Everything
//! about the new parameter is read off that argument -- the type it can declare, and whether its
//! value means the same wherever it is written, which is what lets the other calls pass it too.

use phrost_body::{CallTarget, NamedConstant};
use phrost_hir::{ExprId, FileHir, ImportKind};
use phrost_model::{FileId, Name, TextRange, Visibility};
use phrost_sema::MemberKind;

use crate::{
    SymbolLocation, arguments::extra_in, missing_method::ValueHint, view::FOLLOW_LIMIT,
    view::IndexView,
};

/// The longest value worth repeating at every call.
const LONGEST_VALUE: usize = 80;

/// A piece of code to be written in more than one file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum WrittenPart {
    Text(Box<str>),
    /// A class, for each file to name in its own way.
    Class(Box<str>),
}

/// See the module docs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UndeclaredArgument {
    /// The class declaring the method, `None` for a free function.
    pub container: Option<Name>,
    /// The method's name, or the function's fully qualified one.
    pub callable: Name,
    /// The file declaring it.
    pub file: FileId,
    /// What the callee already takes, by name.
    pub declared: Vec<Name>,
    /// Whether the last of those may be left out.
    pub after_an_optional: bool,
    pub argument: TextRange,
    /// The class or the kind of the value, where a native type can say it.
    pub hint: Option<WrittenPart>,
    pub nullable: bool,
    /// The argument itself, where it reads the same in any file.
    pub value: Option<Vec<WrittenPart>>,
}

impl UndeclaredArgument {
    /// Whether the value is of a built-in kind, or of none that is known, rather than of a class.
    pub fn hint_is_a_kind(&self) -> bool {
        !matches!(self.hint, Some(WrittenPart::Class(_)))
    }
}

impl IndexView<'_> {
    /// The first argument without a parameter in the call whose name or extra arguments hold `at`.
    pub fn undeclared_argument(&self, at: TextRange) -> Option<UndeclaredArgument> {
        let hir = self.current()?.hir();
        let calls = self.file_calls();
        let (call, declared) = calls
            .iter()
            .filter(|call| call.range.contains_range(at) || call.callee_range.contains_range(at))
            .filter_map(|call| {
                let declared = self.parameters_of(hir, call)?;
                let extra = extra_in(hir, call, &declared)?;
                let on_it = extra.range.contains_range(at) || call.callee_range.contains_range(at);
                on_it.then_some((call, declared))
            })
            .min_by_key(|(call, _)| call.range.len())?;
        if self.callee_takes_more_than_it_names(hir, call) {
            return None;
        }
        let location = self.declaration_of_call(hir, call)?;
        let argument = call.arguments.get(declared.len())?;
        let (hint, nullable) = phrost_body::value_path_of(hir, argument.value)
            .and_then(|path| self.hint_held_by(hir, argument.range.start(), &path))
            .map_or((None, false), |(hint, nullable)| (Some(hint), nullable));
        Some(UndeclaredArgument {
            container: location.container,
            callable: location.fqn,
            file: location.file,
            after_an_optional: declared.last().is_some_and(|last| last.has_default()),
            declared: declared.iter().map(|one| one.name().clone()).collect(),
            argument: argument.range,
            hint: hint.map(|hint| match hint {
                ValueHint::Class(class) => WrittenPart::Class(class.as_str().into()),
                ValueHint::Kind(kind) => WrittenPart::Text(kind.into()),
            }),
            nullable,
            value: self.the_same_anywhere(hir, argument.value, argument.range),
        })
    }

    /// The declaration a call runs, by the name it is declared under.
    fn declaration_of_call(
        &self,
        hir: &FileHir,
        call: &phrost_body::CallSite,
    ) -> Option<SymbolLocation> {
        let member = |class: &Name, name: &str| {
            self.member_location(class.as_str(), MemberKind::Method, name)
                .filter(|location| !location.from_docblock)
        };
        match &call.target {
            CallTarget::Member { receiver, name } => {
                let at = call.receiver_at();
                let held = self.resolve_path(at, hir, receiver, FOLLOW_LIMIT)?;
                let class =
                    self.declaring_class(at, hir, &held, MemberKind::Method, name.as_str())?;
                member(&class, name.as_str())
            }
            CallTarget::Function(reference) => {
                let written = hir.name_ref(*reference);
                self.resolve_name(
                    call.range.start(),
                    written.path.as_str(),
                    written.anchor,
                    ImportKind::Function,
                )
            }
            CallTarget::Constructor(target) => {
                let class = self.class_of_target(call.range.start(), hir, *target)?;
                member(&class, "__construct")
            }
            CallTarget::Invoked(_) => None,
        }
    }

    /// The argument as code that gives the same value in every file, which is also what PHP takes
    /// as a parameter's default: literals, and constants everybody may read.
    fn the_same_anywhere(
        &self,
        hir: &FileHir,
        value: ExprId,
        range: TextRange,
    ) -> Option<Vec<WrittenPart>> {
        let text = self.text_in(range)?;
        if text.len() > LONGEST_VALUE || text.contains('\n') {
            return None;
        }
        // `__CLASS__` is a literal to the tree, and names the class it is written in.
        let is_plain = |at| self.text_in(at).is_some_and(|text| !text.starts_with("__"));
        let mut classes: Vec<(TextRange, Name)> = Vec::new();
        for constant in phrost_body::constants_only(hir, value, is_plain)? {
            match constant {
                NamedConstant::OfAClass { class, name } => {
                    let written = hir.name_ref(class);
                    let class = self
                        .resolve_name(
                            written.range.start(),
                            written.path.as_str(),
                            written.anchor,
                            ImportKind::ClassLike,
                        )?
                        .fqn;
                    if !name.as_str().eq_ignore_ascii_case("class") {
                        let location = self.member_location(
                            class.as_str(),
                            MemberKind::ClassConstant,
                            name.as_str(),
                        )?;
                        if location
                            .member_modifiers
                            .is_some_and(|modifiers| modifiers.visibility != Visibility::Public)
                        {
                            return None;
                        }
                    }
                    classes.push((written.range, class));
                }
                // One of a namespace is another constant, or none, from the next one.
                NamedConstant::Global(constant) => {
                    let written = hir.name_ref(constant);
                    let location = self.resolve_name(
                        written.range.start(),
                        written.path.as_str(),
                        written.anchor,
                        ImportKind::Constant,
                    )?;
                    if location.fqn.as_str().contains('\\') {
                        return None;
                    }
                }
            }
        }
        classes.sort_by_key(|(at, _)| at.start());
        let mut parts = Vec::new();
        let mut from = range.start();
        for (at, class) in classes {
            parts.push(WrittenPart::Text(
                self.text_in(TextRange::new(from, at.start()))?.into(),
            ));
            parts.push(WrittenPart::Class(class.as_str().into()));
            from = at.end();
        }
        parts.push(WrittenPart::Text(
            self.text_in(TextRange::new(from, range.end()))?.into(),
        ));
        parts.retain(|part| !matches!(part, WrittenPart::Text(text) if text.is_empty()));
        Some(parts)
    }
}
