//! A selection lifted into a private method of the class around it.
//!
//! Which selection, and what has to travel in and out of it, is [`phrost_body::detachable_at`].
//! What this adds is everything that needs the file or the index: whether a call writes the local
//! it is passed, what the values handed over are, what the method may be called, and the few words
//! a body layer cannot see -- `yield`, a `break 2`, `func_get_args()` -- that mean something else
//! once the code is in another function.
//!
//! # How precise a type is
//!
//! In two halves, because PHP has two places for one. The declaration states what
//! [`hint_of_value`](IndexView::hint_of_value) will vouch for -- one class, one scalar kind, null
//! beside it -- and a tag states the rest: `list<Order>`, the shape of a record, a union. A tag
//! that would only repeat the declaration is not made.

use std::collections::HashMap;

use phrost_body::{DetachedReturns, PassedAway, PathRoot, ValuePath};
use phrost_hir::{ExprId, FileHir, MemberData, MemberKind, body::ExprData};
use phrost_model::{Name, TextRange, TextSize, short_name};

use crate::{
    detached_code::Code,
    variables::Naming,
    view::{FOLLOW_LIMIT, IndexView},
};

/// A method to make out of a selection, and everything writing it needs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MethodExtraction {
    /// What moves and what the call replaces: whole statements with the comments selected around
    /// them, or one expression.
    pub range: TextRange,
    /// Strings that run over a line's end, whose lines are data and keep the indentation they have.
    pub strings: Vec<TextRange>,
    pub name: String,
    pub is_static: bool,
    pub parameters: Vec<MethodParameter>,
    pub result: MethodResult,
    /// The `$total = ` in front of the last statement's value, where a `return` can stand instead.
    pub ends_assigning: Option<TextRange>,
    /// What it throws out of the method, its own `try`s aside. Fully qualified, no leading `\`.
    pub throws: Vec<Name>,
    /// What the method returns. Empty halves for one that hands nothing back, which is `void`.
    pub returns: ValueType,
    /// Where the method goes: after the one the selection was in.
    pub at: TextSize,
    /// What the selected code is indented by where it stands.
    pub depth: String,
    /// What a member of the class is indented by, and a body inside it.
    pub indent: String,
    pub step: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MethodParameter {
    /// Without the leading `$`, as names are stored everywhere else.
    pub name: Name,
    pub by_reference: bool,
    /// Whether the method around it keeps the value out of stack traces, which the new one then has
    /// to as well.
    pub is_sensitive: bool,
    pub ty: ValueType,
}

/// What a value is, in the two places PHP writes it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ValueType {
    /// For the declaration, spelled as this file names classes.
    pub native: Option<String>,
    /// For a tag, when it says more than [`Self::native`] does.
    pub documented: Option<String>,
}

/// What the call does with what the method hands back.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MethodResult {
    /// Nothing comes back.
    Nothing,
    /// The locals the code after the selection goes on reading.
    Locals(Vec<Name>),
    /// The method around it returns what the new one does.
    Returned,
    /// The selection was an expression, and the call stands where it did.
    Value,
}

impl IndexView<'_> {
    /// The method the selection at `at` could become.
    pub fn method_extraction_at(&self, at: TextRange) -> Option<MethodExtraction> {
        if at.is_empty() || self.is_template() {
            return None;
        }
        let open = self.current()?;
        let (hir, text) = (open.hir(), open.text());
        let selected = trimmed(text, at)?;
        let method = enclosing_method(hir, selected)?;
        let class = self.enclosing_class(selected.start())?;

        let calls = self.file_calls();
        let mut arguments: HashMap<ExprId, usize> = HashMap::new();
        for (index, call) in calls.iter().enumerate() {
            if method.full_range.contains_range(call.range) {
                arguments.extend(
                    call.arguments
                        .iter()
                        .map(|argument| (argument.value, index)),
                );
            }
        }
        let may_write = |argument: ExprId| {
            matches!(
                hir.expr(argument),
                ExprData::Variable { .. } | ExprData::Index { .. }
            ) && arguments
                .get(&argument)
                .and_then(|&index| self.passed_by_reference(hir, &calls[index], argument))
                // Nothing known about the callee, or a shape that is no call site.
                .unwrap_or(true)
        };
        let found = phrost_body::detachable_at(hir, selected, PassedAway(&may_write))?;

        let code = Code { hir, text };
        let moved = code.with_comments(selected, found.range)?;
        if code.means_something_else_elsewhere(moved)
            || found
                .jumps
                .iter()
                .any(|(jump, loops)| code.levels_left(*jump).is_none_or(|left| left > *loops))
        {
            return None;
        }
        // Inside a string only a variable, a property or a method of one may stand, and a call to
        // one is a different spelling of it than the braces around it allow for.
        if found.expression.is_some() && code.inside_a_string(found.range) {
            return None;
        }
        if found.returns == DetachedReturns::Always
            && (code.returns_a_reference(method) || code.holds_word(method.full_range, "yield"))
        {
            return None;
        }

        let parameters = found
            .inputs
            .iter()
            .map(|input| {
                let mut ty = match input.is_bound_elsewhere {
                    true => ValueType::default(),
                    false => self.type_of_local(hir, found.range.start(), &input.name, &class),
                };
                if ty.native.is_none() && !input.is_bound_elsewhere {
                    ty.native = self.declared_and_untouched(hir, method, &input.name, found.range);
                    if ty.native.is_some() {
                        ty.documented = ty.documented.filter(|written| says_more(written));
                    }
                }
                MethodParameter {
                    name: input.name.clone(),
                    by_reference: input.by_reference,
                    is_sensitive: hir.param_list(method.params).iter().any(|&id| {
                        let param = hir.param(id);
                        param.name == input.name
                            && code.holds_word(param.full_range, "SensitiveParameter")
                    }),
                    ty,
                }
            })
            .collect();

        // One past the last byte: the offset right behind a `}` is still inside the block to
        // everything that answers a cursor, and there the branch was certainly taken.
        let after = found.range.end() + TextSize::from(1);
        let (result, returns) = match (found.expression, found.returns, found.outputs.as_slice()) {
            (Some(expression), ..) => {
                let path = phrost_body::value_path_of(hir, expression);
                let returns = path
                    .map(|path| self.type_of_value(hir, found.range.start(), &path, &class))
                    .unwrap_or_default();
                (MethodResult::Value, returns)
            }
            (None, DetachedReturns::Always, _) => (
                MethodResult::Returned,
                ValueType {
                    native: method
                        .type_ref
                        .map(|written| phrost_hir::render::render_type_ref(hir, written)),
                    documented: None,
                },
            ),
            (None, DetachedReturns::Throws, _) => {
                let never = Some("never".to_owned());
                let says_so = self
                    .skeleton
                    .php_at_least(phrost_model::PhpVersion::PHP_8_1);
                (
                    MethodResult::Nothing,
                    match says_so {
                        true => ValueType {
                            native: never,
                            documented: None,
                        },
                        false => ValueType {
                            native: None,
                            documented: never,
                        },
                    },
                )
            }
            (None, _, []) => (MethodResult::Nothing, ValueType::default()),
            (None, _, [one]) => (
                MethodResult::Locals(vec![one.clone()]),
                self.type_of_local(hir, after, one, &class),
            ),
            (None, _, several) => {
                let each: Vec<String> = several
                    .iter()
                    .map(|name| {
                        let ty = self.type_of_local(hir, after, name, &class);
                        ty.documented
                            .or_else(|| {
                                self.written_out(hir, after, &local(name), Naming::Qualified)
                            })
                            .unwrap_or_else(|| "mixed".to_owned())
                    })
                    .collect();
                (
                    MethodResult::Locals(several.to_vec()),
                    ValueType {
                        native: Some("array".to_owned()),
                        documented: Some(format!("array{{{}}}", each.join(", "))),
                    },
                )
            }
        };

        let wanted = match (&result, found.expression) {
            (_, Some(_)) => self.extraction_at(found.range).map(|found| found.name),
            (MethodResult::Locals(names), _) if names.len() == 1 => {
                Some(format!("build{}", capitalized(names[0].as_str())))
            }
            _ => None,
        }
        .unwrap_or_else(|| "extracted".to_owned());

        let indent = self.indentation_at(method.full_range.start());
        let step = hir
            .stmt_list(hir.body(method.body?).statements)
            .first()
            .map(|&first| self.indentation_at(hir.stmt(first).range().start()))
            .and_then(|inside| inside.strip_prefix(&indent).map(str::to_owned))
            .filter(|step| !step.is_empty())
            .unwrap_or_else(|| "    ".to_owned());

        Some(MethodExtraction {
            range: moved,
            strings: hir
                .string_literals()
                .filter(|string| moved.contains_range(*string))
                .filter(|string| code.slice(*string).contains('\n'))
                .collect(),
            name: self.unused_method_name(&class, &wanted),
            is_static: method.modifiers.is_static(),
            parameters,
            result,
            ends_assigning: found.ends_assigning,
            throws: self.thrown_out_of(hir, method.body?, found.range),
            returns,
            at: method.full_range.end(),
            depth: self.indentation_at(moved.start()),
            indent,
            step,
        })
    }

    /// Whether the callee takes `argument` by reference. `None` when it is not known.
    fn passed_by_reference(
        &self,
        hir: &FileHir,
        call: &phrost_body::CallSite,
        argument: ExprId,
    ) -> Option<bool> {
        let params = self.parameters_of(hir, call)?;
        Some(
            crate::arguments::paired(&call.arguments, &params)
                .into_iter()
                .any(|(site, param)| site.value == argument && param.by_reference()),
        )
    }

    fn type_of_local(&self, hir: &FileHir, at: TextSize, name: &Name, class: &Name) -> ValueType {
        self.type_of_value(hir, at, &local(name), class)
    }

    fn type_of_value(
        &self,
        hir: &FileHir,
        at: TextSize,
        path: &ValuePath,
        class: &Name,
    ) -> ValueType {
        let native = self.hint_of_value(hir, at, path, class).map(|hint| {
            let ty = self.as_this_file_names_it(at, &hint.ty);
            match hint.nullable {
                true => format!("?{ty}"),
                false => ty,
            }
        });
        let documented = self
            .written_out(hir, at, path, Naming::Qualified)
            // The name an anonymous class goes by in here, which nothing can write.
            .filter(|written| !written.contains("class@anonymous"))
            .filter(|written| match &native {
                None => written != "mixed" && written != "null",
                Some(_) => says_more(written),
            });
        ValueType { native, documented }
    }

    fn written_out(
        &self,
        hir: &FileHir,
        at: TextSize,
        path: &ValuePath,
        naming: Naming,
    ) -> Option<String> {
        let held = self.resolve_path(at, hir, path, FOLLOW_LIMIT)?;
        self.render_held(at, hir, &held, naming)
            .map(|written| Self::without_refinements(without_literals(&written)))
            // `$rows = []` above the code that fills it: true, and not what the value is for.
            .map(|written| written.replace("array{}", "array"))
    }

    /// `\App\Order` as `Order` where that is what `Order` means in this file.
    fn as_this_file_names_it(&self, at: TextSize, written: &str) -> String {
        let Some(fqn) = written.strip_prefix('\\') else {
            return written.to_owned();
        };
        let short = short_name(fqn);
        let same = self
            .resolve_name(
                at,
                short,
                phrost_hir::NameAnchor::Relative,
                phrost_hir::ImportKind::ClassLike,
            )
            .is_some_and(|found| found.fqn.as_str().eq_ignore_ascii_case(fqn));
        match same {
            true => short.to_owned(),
            false => written.to_owned(),
        }
    }

    /// What the method around the selection declares for a parameter nothing has written to yet: a
    /// union, say, which a value alone does not vouch for and a signature does.
    fn declared_and_untouched(
        &self,
        hir: &FileHir,
        method: &MemberData,
        name: &Name,
        selection: TextRange,
    ) -> Option<String> {
        let param = hir
            .param_list(method.params)
            .iter()
            .map(|&id| hir.param(id))
            .find(|param| param.name == *name && !param.is_variadic)?;
        let written = self
            .local_occurrences(selection.start(), name.as_str())
            .iter()
            .any(|occurrence| {
                occurrence.kind != phrost_body::OccurrenceKind::Read
                    && occurrence.range != param.name_range
                    && occurrence.range.start() < selection.start()
            });
        let ty = param.type_ref.filter(|_| !written)?;
        Some(phrost_hir::render::render_type_ref(hir, ty))
    }

    /// `wanted`, or that with a number after it where the class has one already -- or where a class
    /// using the trait does, whose own method would then be the one the call reaches.
    fn unused_method_name(&self, class: &Name, wanted: &str) -> String {
        let mut tables = vec![self.members(class.as_str())];
        let is_a_trait = |name: &Name| {
            self.class_header(name.as_str())
                .is_some_and(|header| header.kind == phrost_sema::ClassKind::Trait)
        };
        let mut traits: Vec<Name> = vec![class.clone()];
        // A trait may use a trait, and nobody nests them deeper than this.
        for _ in 0..4 {
            traits.retain(is_a_trait);
            if traits.is_empty() {
                break;
            }
            traits = self.implementers_of_any(&traits, usize::MAX);
            tables.extend(traits.iter().map(|user| self.members(user.as_str())));
        }
        let taken = |name: &str| {
            tables.iter().any(|table| {
                table.members().iter().any(|member| {
                    member.row.kind == phrost_sema::MemberKind::Method
                        && member.row.name.as_str().eq_ignore_ascii_case(name)
                })
            })
        };
        std::iter::once(wanted.to_owned())
            .chain((2..100).map(|nth| format!("{wanted}{nth}")))
            .find(|name| !taken(name))
            .unwrap_or_else(|| wanted.to_owned())
    }
}

/// Whether a type says more than the declaration beside it can: brackets are the whole of what one
/// has no way to write, and a `|` left without any is a union or a null it states already.
///
/// Not where one side of a union is the bare word: it covers the other.
fn says_more(written: &str) -> bool {
    let mut depth = 0_usize;
    let covered = written
        .split(|ch: char| {
            depth = match ch {
                '<' | '{' | '[' | '(' => depth + 1,
                '>' | '}' | ']' | ')' => depth.saturating_sub(1),
                _ => depth,
            };
            ch == '|' && depth == 0
        })
        .any(|side| side == "array");
    !covered && written.contains(['<', '{', '[', '('])
}

fn local(name: &Name) -> ValuePath {
    ValuePath {
        root: PathRoot::Local(name.clone()),
        steps: Vec::new(),
        may_be_absent: false,
    }
}

/// The selection without the whitespace at its ends, which an editor's line selection always has.
fn trimmed(text: &str, at: TextRange) -> Option<TextRange> {
    let from = usize::from(at.start());
    let written = text.get(from..usize::from(at.end()))?;
    let start = from + (written.len() - written.trim_start().len());
    let end = from + written.trim_end().len();
    (start < end).then_some(())?;
    Some(TextRange::new(
        TextSize::try_from(start).ok()?,
        TextSize::try_from(end).ok()?,
    ))
}

fn enclosing_method(hir: &FileHir, at: TextRange) -> Option<&MemberData> {
    hir.classes()
        .flat_map(|(_, class)| hir.member_list(class.members).iter().copied())
        .map(|id| hir.member(id))
        .filter(|member| member.kind == MemberKind::Method)
        .filter(|member| {
            member
                .body
                .is_some_and(|body| hir.body(body).range.contains_range(at))
        })
        .min_by_key(|member| member.full_range.len())
}

/// `'paid'` as `string`: a tag on a parameter says what may be passed, and a literal in one is the
/// single value this call happens to hold. A shape's quoted key is a key and stays.
fn without_literals(written: &str) -> String {
    let mut out = String::with_capacity(written.len());
    let mut rest = written;
    while let Some(at) = rest.find('\'') {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at + 1..].find('\'').map(|end| at + end + 2) else {
            break;
        };
        match rest[end..].starts_with([':', '?']) {
            true => out.push_str(&rest[at..end]),
            false => out.push_str("string"),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    // `'desk'|'till'` is now `string|string`.
    while let Some(at) = out.find("string|string")
        && !out[..at].ends_with('-')
    {
        out.replace_range(at.."string|".len() + at, "");
    }
    out
}

fn capitalized(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}
