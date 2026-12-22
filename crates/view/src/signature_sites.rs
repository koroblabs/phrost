//! Where the current file writes a signature, and what each call in it passes.
//!
//! What changing a signature needs to know about one file: the parameters as text to move, what a
//! body does with each, and the arguments of every call with what evaluating one does. Which calls
//! reach which signature is a reference search's answer and not repeated here.

use phrost_body::{ArgumentEffect, CallTarget};
use phrost_hir::{
    DocblockId, FileHir, ParamId, TypeRefData, TypeRefId,
    body::{ClassTarget, ClosureKind},
};
use phrost_model::{Name, RelativeTy, TextRange, TextSize, Visibility};
use phrost_sema::MemberKind;

use crate::{documentation::Docblock, view::IndexView};

pub use phrost_body::ArgumentEffect as Effect;

/// A method's or a function's signature as the current file writes it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignatureSite {
    /// The class declaring the method, `None` for a free function.
    pub container: Option<Name>,
    /// The method's name, or the function's fully qualified one.
    pub callable: Name,
    pub name_range: TextRange,
    pub parameters: Vec<ParameterSite>,
    pub docblock: Option<Docblock>,
    /// Whether the body reads its arguments by position -- `func_get_args()`.
    pub reads_own_arguments: bool,
    /// What its attributes are called, PHP's own left out: each hands the method to somebody.
    pub attributes: Vec<String>,
    /// Whether its class is one written as an attribute, which passes arguments no call shows.
    pub of_an_attribute: bool,
}

/// One parameter as written, attributes and default included.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ParameterSite {
    pub name: Name,
    pub name_range: TextRange,
    pub range: TextRange,
    pub is_variadic: bool,
    pub has_default: bool,
    /// The visibility of the property it declares.
    pub promotes: Option<Visibility>,
    pub has_attributes: bool,
    /// Whether its type is a class, nullable or not.
    pub is_an_object: bool,
}

/// One call and the arguments it writes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WrittenCall {
    /// The callee's name, which is the range a reference search answers with.
    pub callee: TextRange,
    pub arguments: Vec<WrittenArgument>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WrittenArgument {
    pub range: TextRange,
    /// Written as `name: value`.
    pub label: Option<Name>,
    pub spread: bool,
    pub effect: ArgumentEffect,
}

/// A `new static(...)` handing over arguments: which constructor it runs is the caller's class's.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LateConstruction {
    pub at: TextRange,
    /// The class it is written in, and the method.
    pub class: Name,
    pub method: Name,
}

impl IndexView<'_> {
    /// The signature whose parameter `at` is on, and which of them that is.
    ///
    /// Asked at every rest of the cursor, so the ranges come first and nothing is resolved until
    /// one holds it.
    pub fn signature_at(&self, at: TextRange) -> Option<(SignatureSite, usize)> {
        let site = self.signatures(|hir, params, _| {
            params
                .iter()
                .any(|&id| hir.param(id).full_range.contains_range(at))
        });
        let site = site.into_iter().next()?;
        let index = site
            .parameters
            .iter()
            .position(|parameter| parameter.range.contains_range(at))?;
        Some((site, index))
    }

    /// Every signature the current file writes for the callable of that name.
    pub fn signatures_of(&self, callable: &str) -> Vec<SignatureSite> {
        let short = phrost_model::short_name(callable);
        self.signatures(|_, _, name| name.eq_ignore_ascii_case(short))
    }

    fn signatures(
        &self,
        wanted: impl Fn(&FileHir, &[ParamId], &str) -> bool,
    ) -> Vec<SignatureSite> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        let mut found = Vec::new();
        for (_, class) in hir.classes() {
            for &id in hir.member_list(class.members) {
                let member = hir.member(id);
                if member.kind != phrost_hir::MemberKind::Method
                    || member.from_docblock
                    || !wanted(hir, hir.param_list(member.params), member.name.as_str())
                {
                    continue;
                }
                let above_the_class = TextRange::new(
                    class.full_range.start().min(class.name_range.start()),
                    class.name_range.start(),
                );
                found.extend(
                    self.signature_site(
                        hir,
                        member.name_range,
                        member.full_range,
                        hir.param_list(member.params),
                        member.docblock,
                        member.reads_own_arguments,
                        self.attributes_in(above_the_class)
                            .iter()
                            .any(|name| name.eq_ignore_ascii_case("Attribute")),
                    ),
                );
            }
        }
        for (_, function) in hir.functions() {
            if wanted(hir, hir.param_list(function.params), function.name.as_str()) {
                found.extend(self.signature_site(
                    hir,
                    function.name_range,
                    function.full_range,
                    hir.param_list(function.params),
                    function.docblock,
                    function.reads_own_arguments,
                    false,
                ));
            }
        }
        found
    }

    #[allow(clippy::too_many_arguments)]
    fn signature_site(
        &self,
        hir: &FileHir,
        name_range: TextRange,
        full_range: TextRange,
        params: &[ParamId],
        docblock: Option<DocblockId>,
        reads_own_arguments: bool,
        of_an_attribute: bool,
    ) -> Option<SignatureSite> {
        let owner = self.enclosing_declaration(name_range.start())?;
        let parameters = params
            .iter()
            .map(|&id| {
                let param = hir.param(id);
                ParameterSite {
                    name: param.name.clone(),
                    name_range: param.name_range,
                    range: param.full_range,
                    is_variadic: param.is_variadic,
                    has_default: param.has_default,
                    promotes: param
                        .promotion
                        .as_ref()
                        .map(|promotion| promotion.visibility),
                    has_attributes: self
                        .text_in(param.full_range)
                        .is_some_and(|written| written.starts_with("#[")),
                    is_an_object: param.type_ref.is_some_and(|ty| names_a_class(hir, ty)),
                }
            })
            .collect();
        Some(SignatureSite {
            container: owner.container,
            callable: owner.fqn,
            name_range,
            parameters,
            docblock: docblock.map(|id| {
                let docblock = hir.docblock(id);
                Docblock {
                    text: docblock.text.as_ref().into(),
                    range: docblock.range,
                }
            }),
            reads_own_arguments,
            attributes: self
                .attributes_in(TextRange::new(
                    full_range.start().min(name_range.start()),
                    name_range.start(),
                ))
                .into_iter()
                .filter(|name| {
                    !THE_LANGUAGES_OWN
                        .iter()
                        .any(|own| own.eq_ignore_ascii_case(name))
                })
                .collect(),
            of_an_attribute,
        })
    }

    /// The short name of each attribute group opened in `range`.
    fn attributes_in(&self, range: TextRange) -> Vec<String> {
        self.text_in(range)
            .unwrap_or_default()
            .split("#[")
            .skip(1)
            .map(|written| {
                let name: String = written
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '\\'))
                    .collect();
                phrost_model::short_name(&name).to_owned()
            })
            .collect()
    }

    /// Everywhere the body of a signature uses one of its parameters, and for a private promoted
    /// one everywhere the file reads the property. `None` where that cannot be told.
    pub fn uses_of_parameter(&self, parameter: &ParameterSite) -> Option<Vec<TextRange>> {
        let hir = self.current()?.hir();
        let name = parameter.name.as_str();
        let mut uses = phrost_body::parameter_uses(hir, parameter.name_range, name)?;
        let Some(visibility) = parameter.promotes else {
            return Some(uses);
        };
        // Only a private property is this file's to answer for, and a trait's code runs in the
        // class that uses it.
        let class = self.enclosing_class(parameter.name_range.start())?;
        let composed = self
            .class_header(class.as_str())
            .is_none_or(|header| !header.uses.is_empty());
        if visibility != Visibility::Private
            || composed
            || parameter.has_attributes
            || self.reaches_a_member_by_a_computed_name()
        {
            return None;
        }
        uses.extend(
            self.member_accesses_named(name, MemberKind::Property)
                .iter()
                .map(|access| access.range),
        );
        Some(uses)
    }

    /// Everywhere the body of a signature already writes a variable called `name`.
    pub fn variable_uses(&self, site: &SignatureSite, name: &str) -> Vec<TextRange> {
        self.current().map_or_else(Vec::new, |open| {
            phrost_body::variable_uses(open.hir(), site.name_range, name)
        })
    }

    /// Whether `offset` is in a closure of the declaration named at `declared` that sees of the
    /// variables around it only the ones it lists.
    pub fn is_in_a_closure_of(&self, declared: TextRange, offset: TextSize) -> bool {
        self.current().is_some_and(|open| {
            open.hir().closures_around(offset).any(|(kind, range)| {
                range.start() > declared.start()
                    && matches!(kind, ClosureKind::Closure | ClosureKind::StaticClosure)
            })
        })
    }

    /// Every call the current file writes, by where its callee is named.
    pub fn written_calls(&self) -> Vec<WrittenCall> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        self.file_calls()
            .iter()
            .map(|call| WrittenCall {
                callee: call.callee_range,
                arguments: call
                    .arguments
                    .iter()
                    .map(|argument| WrittenArgument {
                        range: argument.range,
                        label: argument.name.clone(),
                        spread: argument.spread,
                        effect: phrost_body::argument_effect(hir, argument.value),
                    })
                    .collect(),
            })
            .collect()
    }

    /// Every `new static(...)` in the current file that passes something.
    pub fn late_constructions(&self) -> Vec<LateConstruction> {
        self.file_calls()
            .iter()
            .filter(|call| !call.arguments.is_empty())
            .filter(|call| {
                matches!(
                    call.target,
                    CallTarget::Constructor(ClassTarget::Relative {
                        relative: RelativeTy::Static,
                        ..
                    })
                )
            })
            .filter_map(|call| {
                let written_in = self.enclosing_declaration(call.range.start())?;
                Some(LateConstruction {
                    at: call.callee_range,
                    class: written_in.container?,
                    method: written_in.fqn,
                })
            })
            .collect()
    }

    /// Whether `offset` is inside a comment, a docblock included.
    pub fn is_in_a_comment(&self, offset: TextSize) -> bool {
        self.current().is_some_and(|open| {
            open.hir()
                .comment_ranges()
                .iter()
                .any(|comment| comment.contains(offset))
        })
    }

    /// The end of the comment starting at `offset`, a line break it ends with left out.
    pub fn comment_from(&self, offset: TextSize) -> Option<TextSize> {
        let open = self.current()?;
        let comment = open
            .hir()
            .comment_ranges()
            .iter()
            .find(|comment| comment.start() == offset)?;
        let written = self.text_in(*comment)?.trim_end();
        Some(comment.start() + TextSize::of(written))
    }

    /// The comment ending at `offset`, read the same way.
    pub fn comment_until(&self, offset: TextSize) -> Option<TextRange> {
        let open = self.current()?;
        open.hir()
            .comment_ranges()
            .iter()
            .filter(|comment| comment.start() < offset && offset <= comment.end())
            .map(|comment| {
                let written = self.text_in(*comment).unwrap_or_default().trim_end();
                TextRange::at(comment.start(), TextSize::of(written))
            })
            .find(|comment| comment.end() == offset)
    }

    /// Whether some template writes the name, which may be a call to a method of that name.
    pub fn a_template_writes(&self, name: &str) -> bool {
        self.skeleton.a_template_writes(name)
    }

    /// Whether every PHP the project runs on has `f(name: $value)`.
    pub fn has_named_arguments(&self) -> bool {
        self.skeleton
            .php_at_least(phrost_model::PhpVersion::PHP_8_0)
    }
}

fn names_a_class(hir: &FileHir, ty: TypeRefId) -> bool {
    match hir.type_ref(ty) {
        TypeRefData::Named(_) => true,
        TypeRefData::Nullable(inner) => names_a_class(hir, *inner),
        _ => false,
    }
}

/// The attributes PHP itself reads, none of which calls anything.
const THE_LANGUAGES_OWN: [&str; 5] = [
    "Override",
    "Deprecated",
    "NoDiscard",
    "ReturnTypeWillChange",
    "Pure",
];
