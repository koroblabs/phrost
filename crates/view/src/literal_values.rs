//! A literal written where a declaration lists the values it takes.
//!
//! `@param 'asc'|'desc' $dir` is a string to every judgement that asks what kind a value is, and
//! the one question those cannot answer is which string. A literal argument is the one value whose
//! answer is in the text: `order('up')` is `'up'`, which is neither -- PHPStan reports it, and so
//! does reading the code.

use phrost_hir::{FileHir, TypeRefData, TypeRefId};
use phrost_model::{BuiltinTy, LiteralTy};
use phrost_ty::{TypeId, TypeRef};

use crate::{IndexView, compat::Expectation, locals::identity::Spelled, resolve::Held};

impl IndexView<'_> {
    /// Whether `expr` is a string or int literal and `expected` lists the values it takes -- every
    /// operand a literal, or the null beside them -- none of which it is.
    ///
    /// Silent wherever a value it does not list could still arrive: an operand that is a whole
    /// kind (`'auto'|int`) took the value by kind already, and in a file without strict types a
    /// literal of the other kind may convert -- `'1'` to a `0|1` arrives as `1`.
    pub(crate) fn literal_value_refused(
        &self,
        hir: &FileHir,
        expr: phrost_hir::ExprId,
        expected: Expectation,
    ) -> bool {
        let Some(value) = self.literal_value(hir, expr) else {
            return false;
        };
        let mut listed = Vec::new();
        let complete = match expected {
            Expectation::Stored(ty) => self.stored_values(ty, &mut listed),
            Expectation::Written(id) => Self::written_values(hir, id, &mut listed),
        };
        if !complete || listed.is_empty() || listed.iter().any(|literal| value.fits(literal)) {
            return false;
        }
        let of_its_kind = |literal: &LiteralTy| {
            matches!(
                (value, literal),
                (Spelled::String(_), LiteralTy::String(_))
                    | (
                        Spelled::Int(_),
                        LiteralTy::Int(_) | LiteralTy::IntRange { .. }
                    )
            )
        };
        hir.strict_types() || listed.iter().all(of_its_kind)
    }

    /// The values an interned type lists, into `out`; `false` where an operand is not a value.
    pub(crate) fn stored_values(&self, ty: TypeId, out: &mut Vec<LiteralTy>) -> bool {
        let types = self.skeleton.types();
        if let Some(literal) = types.literal_of(ty) {
            out.push(literal.clone());
            return true;
        }
        match types.get(ty) {
            TypeRef::Union(parts) => types
                .operands(*parts)
                .iter()
                .all(|&part| self.stored_values(part, out)),
            TypeRef::Nullable(inner) => self.stored_values(*inner, out),
            TypeRef::Builtin(BuiltinTy::Null) => true,
            _ => false,
        }
    }

    /// The same, for a type written in the file being read.
    pub(crate) fn written_values(hir: &FileHir, id: TypeRefId, out: &mut Vec<LiteralTy>) -> bool {
        if let Some(literal) = hir.literal_type(id) {
            out.push(literal.clone());
            return true;
        }
        match hir.type_ref(id) {
            TypeRefData::Union(parts) => hir
                .type_ref_list(*parts)
                .iter()
                .all(|&part| Self::written_values(hir, part, out)),
            TypeRefData::Nullable(inner) => Self::written_values(hir, *inner, out),
            TypeRefData::Builtin(BuiltinTy::Null) => true,
            _ => false,
        }
    }

    /// Operands of a union about to be built, with every value beside the plain kind it is of
    /// folded into that kind: `non-empty-string|''` is `string`, and `int|0` is `int`.
    ///
    /// The rule the interned union constructor has, for the built spelling -- whose constructor
    /// cannot see that a stored operand is a value, since that takes the table. A union of values
    /// alone is kept (`'sea'|'road'` says which two), and so is anything that says more than the
    /// kind it is of: a `class-string<T>` beside a `''` still names its class.
    pub(crate) fn values_beside_their_kind(&self, hir: &FileHir, operands: Vec<Held>) -> Vec<Held> {
        let operands = self.without_covered_ints(hir, operands);
        let read: Vec<(bool, Option<BuiltinTy>)> = operands
            .iter()
            .map(|held| {
                (
                    self.literal_of_held(hir, held).is_some(),
                    self.plain_kind(hir, held),
                )
            })
            .collect();
        let has = |value: bool, wanted: fn(BuiltinTy) -> bool| {
            read.iter()
                .any(|(literal, kind)| *literal == value && kind.is_some_and(wanted))
        };
        let is_int = |kind: BuiltinTy| kind == BuiltinTy::Int;
        let strings = has(true, BuiltinTy::is_string) && has(false, BuiltinTy::is_string);
        let ints = has(true, is_int) && has(false, is_int);
        if !strings && !ints {
            return operands;
        }
        let joined = read
            .iter()
            .filter_map(|(_, kind)| kind.filter(|kind| kind.is_string()))
            .reduce(|seen, kind| seen.string_join(kind).unwrap_or(seen));
        let mut stood_in = false;
        operands
            .into_iter()
            .zip(read)
            .filter_map(|(held, (literal, kind))| match kind {
                Some(kind) if strings && kind.is_string() => {
                    (!std::mem::replace(&mut stood_in, true))
                        .then(|| Held::Builtin(joined.unwrap_or(kind)))
                }
                Some(BuiltinTy::Int) if ints && literal => None,
                _ => Some(held),
            })
            .collect()
    }

    /// The builtin an operand is and nothing more, in any of its three spellings -- a value's
    /// node is its kind's -- or `None` for anything that says more: a generic, a class, a shape.
    fn plain_kind(&self, hir: &FileHir, held: &Held) -> Option<BuiltinTy> {
        let kind = match held {
            Held::Builtin(kind) => *kind,
            Held::Stored { ty, .. } => match self.skeleton.types().get(*ty) {
                TypeRef::Builtin(kind) => *kind,
                _ => return None,
            },
            Held::Written(id) => match hir.type_ref(*id) {
                TypeRefData::Builtin(kind) => *kind,
                _ => return None,
            },
            _ => return None,
        };
        (kind.is_string() || kind == BuiltinTy::Int).then_some(kind)
    }

    /// Operands with every int value or range another operand's range already holds taken out:
    /// `positive-int|non-negative-int` is `non-negative-int`, which is what `count()`'s two
    /// branches join to. The interned constructor joins ranges that only overlap as well, which
    /// takes a new type; this layer cannot intern one, so it keeps the half that needs none.
    fn without_covered_ints(&self, hir: &FileHir, operands: Vec<Held>) -> Vec<Held> {
        let ints: Vec<Option<LiteralTy>> = operands
            .iter()
            .map(|held| {
                self.literal_of_held(hir, held)
                    .filter(|literal| literal.kind() == BuiltinTy::Int)
            })
            .collect();
        if ints.iter().flatten().count() < 2 {
            return operands;
        }
        operands
            .into_iter()
            .enumerate()
            .filter(|(index, _)| {
                let Some(mine) = &ints[*index] else {
                    return true;
                };
                // Covered by another -- and of two equal ones, the first is kept.
                !ints.iter().enumerate().any(|(other, theirs)| {
                    other != *index
                        && theirs.as_ref().is_some_and(|theirs| {
                            theirs.covers_ints(mine)
                                && (!mine.covers_ints(theirs) || other < *index)
                        })
                })
            })
            .map(|(_, held)| held)
            .collect()
    }
}
