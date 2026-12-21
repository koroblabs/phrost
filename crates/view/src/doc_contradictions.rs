//! A docblock type the native hint beside it rules out.
//!
//! `@param string $a` over `int $a` is a claim no call can honour: PHP refuses every string at the
//! door, so the docblock describes a function that does not exist. Which type wins is already
//! settled elsewhere -- the hint, whenever the docblock does not refine it -- so this is not about
//! what the body sees; it is that the documentation is wrong and a reader trusts it. PHPStan reports
//! the same pair ("PHPDoc tag @param ... is incompatible with native type").
//!
//! "Rules out" is strict: every alternative the docblock names is one the hint refuses, judged
//! with no conversion -- a docblock is a type and not a call, so weak mode turning `'5'` into `5`
//! says nothing about it. One alternative the hint takes is enough to stay quiet: `@param
//! string|false` over `string` says something true and something extra, which is a different and
//! weaker finding. A name the index cannot place, a template, anything the judgement cannot
//! describe, is never a finding.
//!
//! The second finding is the gap the conformance suite calls style: `?string $name` documented as
//! `@param string`. Nothing is contradicted -- the docblock is narrower, and the hint already holds
//! the null to the body -- but the documentation omits a value every caller may pass. Asked for,
//! not reported by default. Blind to a docblock that says what a container holds -- `@param
//! list<int>` over `?array` -- because lowering puts the hint's null back into exactly that kind
//! (`keeping_the_null`), so what was written is gone before this reads it.

use phrost_hir::{FileHir, ParamId, TypeRefData, TypeRefId};
use phrost_model::{BuiltinTy, Name, TextRange};
use phrost_ty::compat::Fit;

use crate::IndexView;

/// One docblock type that disagrees with the hint it sits over.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DocContradiction {
    /// The parameter's name, or the declaration's for a `@return`.
    pub range: TextRange,
    /// The parameter, or `None` for the return.
    pub parameter: Option<Name>,
    /// Both types as written.
    pub doc: String,
    pub native: String,
    pub kind: DocContradictionKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DocContradictionKind {
    /// No value the docblock names is one the hint takes.
    RuledOut,
    /// The hint takes `null` and the parameter's docblock, otherwise within it, leaves it out.
    OmitsNull,
    /// A class constant's `@var` names no value its declaration could be: `@var positive-int`
    /// over `= 0`. [`DocContradiction::native`] is the value, and the parameter is `None`.
    ValueRuledOut,
}

impl IndexView<'_> {
    /// Every `@param` and `@return` in the current file that disagrees with its hint.
    pub fn doc_contradictions(&self) -> Vec<DocContradiction> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        let mut out = Vec::new();
        for (_, function) in hir.functions() {
            self.params_against_hints(hir, hir.param_list(function.params), &mut out);
            self.return_against_hint(
                hir,
                function.name_range,
                function.return_type,
                function.doc_return_type,
                &mut out,
            );
        }
        for (_, class) in hir.classes() {
            for &member in hir.member_list(class.members) {
                let member = hir.member(member);
                if member.kind != phrost_hir::MemberKind::Method || member.from_docblock {
                    continue;
                }
                self.params_against_hints(hir, hir.param_list(member.params), &mut out);
                // Only a method has parameters or a return; a constant's `@var` is below.
                self.return_against_hint(
                    hir,
                    member.name_range,
                    member.type_ref,
                    member.doc_type_ref,
                    &mut out,
                );
            }
        }
        self.constants_against_values(hir, &mut out);
        out
    }

    /// Every class constant whose `@var` names nothing its value could be.
    ///
    /// Two ways to be outside it, the one PHPStan reports as "PHPDoc tag @var for constant ... is
    /// incompatible with value": a value of another kind (`@var string` over `= 5`), judged as a
    /// docblock against a hint is, and a value the tag's list or range leaves out (`@var 'a'|'b'`
    /// over `= 'c'`, `@var positive-int` over `= 0`), judged with no conversion because a type is
    /// not a call.
    fn constants_against_values(&self, hir: &FileHir, out: &mut Vec<DocContradiction>) {
        for tag in hir.constant_var_tags() {
            let member = hir.member(tag.member);
            let at = member.name_range.start();
            let by_value = tag.value.as_ref().is_some_and(|value| {
                let mut listed = Vec::new();
                Self::written_values(hir, tag.var, &mut listed)
                    && !listed.is_empty()
                    && !listed.iter().any(|literal| literal.admits(value))
            });
            // The value's own type, where the declaration has no hint -- with one, the hint is
            // what the tag sits over and `doc-contradicts-hint` is the finding.
            let by_kind = || {
                member.ty_from_value
                    && member
                        .type_ref
                        .is_some_and(|value| self.rules_out(at, hir, value, tag.var))
            };
            if !by_value && !by_kind() {
                continue;
            }
            out.push(DocContradiction {
                range: member.name_range,
                parameter: None,
                doc: phrost_hir::render::render_type_ref(hir, tag.var),
                native: match (&tag.value, member.type_ref) {
                    (Some(value), _) => value.render(),
                    (None, Some(value)) => phrost_hir::render::render_type_ref(hir, value),
                    (None, None) => continue,
                },
                kind: DocContradictionKind::ValueRuledOut,
            });
        }
    }

    fn params_against_hints(
        &self,
        hir: &FileHir,
        params: &[ParamId],
        out: &mut Vec<DocContradiction>,
    ) {
        for &param in params {
            let param = hir.param(param);
            let (Some(native), Some(doc)) = (param.type_ref, param.doc_type_ref) else {
                continue;
            };
            // `Type ...$types` documented as `@param array<int, Type> $types`: the docblock
            // describes the array the body sees and the hint each element, which are both true.
            if param.is_variadic {
                continue;
            }
            let at = param.name_range.start();
            // A docblock that says what the array holds and leaves the null out had the null put
            // back at lowering, which is what the parameter is -- `@param list<int>` over `?array`
            // -- so the omission is read off the flag lowering kept, not off the type.
            let kind = if self.rules_out(at, hir, doc, native) {
                DocContradictionKind::RuledOut
            } else if param.doc_omits_null || self.omits_null(at, hir, doc, native) {
                DocContradictionKind::OmitsNull
            } else {
                continue;
            };
            let doc = match (param.doc_omits_null, hir.type_ref(doc)) {
                (true, TypeRefData::Nullable(inner)) => {
                    phrost_hir::render::render_type_ref(hir, *inner)
                }
                (true, TypeRefData::Union(parts)) => hir
                    .type_ref_list(*parts)
                    .iter()
                    .filter(|&&part| {
                        !matches!(hir.type_ref(part), TypeRefData::Builtin(BuiltinTy::Null))
                    })
                    .map(|&part| phrost_hir::render::render_type_ref(hir, part))
                    .collect::<Vec<_>>()
                    .join("|"),
                _ => phrost_hir::render::render_type_ref(hir, doc),
            };
            out.push(DocContradiction {
                range: param.name_range,
                parameter: Some(param.name.clone()),
                doc,
                native: phrost_hir::render::render_type_ref(hir, native),
                kind,
            });
        }
    }

    fn return_against_hint(
        &self,
        hir: &FileHir,
        range: TextRange,
        native: Option<TypeRefId>,
        doc: Option<TypeRefId>,
        out: &mut Vec<DocContradiction>,
    ) {
        let (Some(native), Some(doc)) = (native, doc) else {
            return;
        };
        if self.rules_out(range.start(), hir, doc, native) {
            out.push(DocContradiction {
                range,
                parameter: None,
                doc: phrost_hir::render::render_type_ref(hir, doc),
                native: phrost_hir::render::render_type_ref(hir, native),
                kind: DocContradictionKind::RuledOut,
            });
        }
    }

    /// Whether the hint refuses every alternative the docblock names.
    fn rules_out(
        &self,
        at: phrost_model::TextSize,
        hir: &FileHir,
        doc: TypeRefId,
        native: TypeRefId,
    ) -> bool {
        let mut alternatives = Vec::new();
        Alternative::collect(hir, doc, &mut alternatives);
        // `void` and `never` hold no value, so "no value is both" is true of `@return void` over
        // `: void` and says nothing. Over one of them the docblock contradicts it only by naming
        // something to return.
        if let TypeRefData::Builtin(BuiltinTy::Void | BuiltinTy::Never) = hir.type_ref(native) {
            return alternatives.iter().all(|alternative| match alternative {
                Alternative::Null => false,
                Alternative::Written(id) => !matches!(
                    hir.type_ref(*id),
                    TypeRefData::Builtin(BuiltinTy::Void | BuiltinTy::Never)
                ),
            }) && !alternatives.is_empty();
        }
        !alternatives.is_empty()
            && alternatives.iter().all(|alternative| {
                let fit = match alternative {
                    Alternative::Null => self.null_fits_written(at, hir, native),
                    Alternative::Written(id) => self.fit_written_strictly(at, hir, *id, native),
                };
                fit == Fit::Rejected
            })
    }

    /// Whether the hint takes `null`, the docblock does not, and nothing else the docblock says is
    /// known to fall outside the hint -- so the one thing it leaves out is the null.
    fn omits_null(
        &self,
        at: phrost_model::TextSize,
        hir: &FileHir,
        doc: TypeRefId,
        native: TypeRefId,
    ) -> bool {
        // `mixed` takes `null`, and is still not a hint that *says* null: it is what an author
        // writes when PHP has no syntax for the type, or what an interface they implement wrote --
        // PSR-3's `log(mixed $level, ...)` documented `@param LogLevel|int $level` narrows on
        // purpose. Lowering keeps the null out of the docblock for the same reason
        // (`keeping_the_null`); this is the second reader of that rule and has to agree.
        !matches!(hir.type_ref(native), TypeRefData::Builtin(BuiltinTy::Mixed))
            && self.null_fits_written(at, hir, native) == Fit::Accepted
            && self.written_refuses_null(at, hir, doc)
            // Not `Accepted`: an element type against a bare `array` is often undecidable, and
            // what is reported -- the missing null -- is certain either way.
            && self.fit_written_strictly(at, hir, doc, native) != Fit::Rejected
    }
}

impl IndexView<'_> {
    /// Whether a written type certainly leaves out `null`: no `null`, no `?`, no `mixed`, and no
    /// name the index cannot place -- a template may stand for a nullable type. Read off the
    /// spelling rather than asked of the judgement, which answers for what a value may be passed as
    /// and takes a `null` into `string[]`.
    fn written_refuses_null(
        &self,
        at: phrost_model::TextSize,
        hir: &FileHir,
        doc: TypeRefId,
    ) -> bool {
        let mut alternatives = Vec::new();
        Alternative::collect(hir, doc, &mut alternatives);
        alternatives.iter().all(|alternative| match alternative {
            Alternative::Null => false,
            Alternative::Written(id) => match hir.type_ref(*id) {
                TypeRefData::Builtin(builtin) => *builtin != BuiltinTy::Mixed,
                TypeRefData::Named(name) => {
                    let name = hir.name_ref(*name);
                    self.resolve_written_name(at, name.path.as_str(), name.anchor)
                        .is_some()
                }
                _ => true,
            },
        })
    }
}

/// One alternative of a written union, with a `?T` taken apart into `T` and `null` -- the
/// judgement reads a union on the value's side as "every alternative must fit", which is the wrong
/// question here.
enum Alternative {
    Null,
    Written(TypeRefId),
}

impl Alternative {
    fn collect(hir: &FileHir, id: TypeRefId, out: &mut Vec<Self>) {
        match hir.type_ref(id) {
            TypeRefData::Union(parts) => {
                for &part in hir.type_ref_list(*parts) {
                    Self::collect(hir, part, out);
                }
            }
            TypeRefData::Nullable(inner) => {
                out.push(Self::Null);
                Self::collect(hir, *inner, out);
            }
            TypeRefData::Builtin(BuiltinTy::Null) => out.push(Self::Null),
            _ => out.push(Self::Written(id)),
        }
    }
}
