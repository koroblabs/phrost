//! What a value is once an identity found it is not a given array.
//!
//! `if ($row === [null]) { return; }` says nothing about null on the path past it -- `$row` is still
//! an array -- but it says the array is not *that* one. PHP's `===` on arrays compares every slot,
//! keys and order included, so a value differing from the literal differs in at least one slot; and
//! where every slot but one is already the literal's value, the one left is the one that differs.
//! That is the whole rule, and it is all this file holds: anything less certain rules nothing out.

use phrost_hir::{
    ExprId, FileHir,
    body::{ArrayElementKind, ExprData, LiteralKind},
};
use phrost_model::{BuiltinTy, LiteralTy, Name, TextSize};

use crate::{SentinelReach, resolve::Held, view::IndexView};

impl IndexView<'_> {
    /// `held` with what an identity against `literal` failing rules out of it taken off.
    ///
    /// Only a [`Held::Record`] is read, because only a record states every key it holds: a list, a
    /// map or a shape that may hold more keys than it names differs from the literal by a key it
    /// never mentioned as readily as by a value. The keys have to be the literal's, in the
    /// literal's order, for the slots to be compared at all -- otherwise the two are not identical
    /// whatever they hold, and the failed test was always going to fail.
    ///
    /// Then every slot but one must hold *only* the literal's value there, which this can say for
    /// the three literals that are a type of their own -- `null`, `true` and `false`. The one left
    /// loses that value: `array{0: ?string}` against `[null]` is `array{0: string}`. A string or a
    /// number in the literal names one value of a type with many, and a slot holding it is neither
    /// fixed nor narrowed by this, so it settles nothing either way.
    pub(crate) fn not_identical_to(
        &self,
        offset: TextSize,
        hir: &FileHir,
        held: Held,
        literal: ExprId,
    ) -> Held {
        // A string or a number compared on its own: the one alternative that *is* that value goes.
        if let Some(value) = self.literal_value(hir, literal) {
            return self.without_value(offset, hir, held, value);
        }
        let Held::Record(fields) = &held else {
            return held;
        };
        let Some(entries) = Self::literal_entries(hir, literal) else {
            return held;
        };
        if entries.len() != fields.len()
            || entries
                .iter()
                .zip(fields.iter())
                .any(|((key, _), (name, _))| key != name)
        {
            return held;
        }
        let mut differs = None;
        for (index, ((_, kind), (_, field))) in entries.iter().zip(fields.iter()).enumerate() {
            if self.holds_only(hir, field, *kind) {
                continue;
            }
            if differs.replace(index).is_some() {
                return held;
            }
        }
        // Every slot already the literal's means the value *is* the literal, and the branch does
        // not run -- a guard proving a value cannot exist is not something to answer a type with.
        let Some(index) = differs else {
            return held;
        };
        let (_, field) = &fields[index];
        let narrowed = match entries[index].1 {
            LiteralKind::Null => match self.without_null(field.clone()) {
                Some(narrowed) => narrowed,
                None => return held,
            },
            LiteralKind::True => {
                self.of_kind(offset, hir, field.clone(), BuiltinTy::True, false, true)
            }
            LiteralKind::False => {
                self.of_kind(offset, hir, field.clone(), BuiltinTy::False, false, true)
            }
            LiteralKind::Int | LiteralKind::Float | LiteralKind::String => return held,
        };
        let mut fields = fields.to_vec();
        fields[index].1 = narrowed;
        Held::Record(fields.into_boxed_slice())
    }

    /// Whether a slot can hold nothing but the value a literal of `kind` is.
    fn holds_only(&self, hir: &FileHir, field: &Held, kind: LiteralKind) -> bool {
        match kind {
            LiteralKind::Null => self.null_reach_of(hir, field) == SentinelReach::Certain,
            LiteralKind::False => self.false_reach_of(hir, field) == SentinelReach::Certain,
            LiteralKind::True => {
                self.kind_of_held(hir, field) == Some(BuiltinTy::True)
                    && self.null_reach_of(hir, field) == SentinelReach::Impossible
            }
            LiteralKind::Int | LiteralKind::Float | LiteralKind::String => false,
        }
    }

    /// The literal's slots in order, each with its key and the kind of value written there.
    ///
    /// Keyed the way PHP keys it: a bare entry takes the next integer, and an integer key written
    /// out moves the counter past it -- the rule `record_literal_fields` applies to the value side,
    /// so the two key the same literal the same way. `None` for anything the body layer would not
    /// have handed over, which it checked: every entry a literal, every key one too.
    fn literal_entries(hir: &FileHir, literal: ExprId) -> Option<Vec<(Name, LiteralKind)>> {
        let ExprData::ArrayLiteral { elements, .. } = hir.expr(literal) else {
            return None;
        };
        let mut next = 0_usize;
        let mut entries = Vec::new();
        for &element in hir.expr_list(*elements) {
            let (key, value) = match hir.expr(element) {
                ExprData::ArrayElement {
                    kind: ArrayElementKind::LiteralKey { name, .. },
                    value,
                    ..
                } => {
                    if let Ok(written) = name.as_str().parse::<usize>() {
                        next = written.saturating_add(1);
                    }
                    (name.clone(), *value)
                }
                ExprData::ArrayElement { .. } => return None,
                _ => {
                    let key = phrost_model::slot_name(next)?;
                    next += 1;
                    (key, element)
                }
            };
            let ExprData::Literal { kind, .. } = hir.expr(value) else {
                return None;
            };
            entries.push((key, *kind));
        }
        Some(entries)
    }

    /// `held` with every alternative that is exactly `value` taken off: `'foo'|'bar'|int` past
    /// `$key !== 'foo'` is `'bar'|int`, as it is when PHP runs the code.
    ///
    /// Only an alternative that is *that* value goes. One that may be it among others -- a plain
    /// `string` -- stays whole, because ruling one value out of a kind with many leaves the kind.
    /// Sound under `!=` as well as `!==`: a value is loosely equal to itself, so whatever survives a
    /// loose inequality survives this, and possibly more -- `1` against `'1'` is not taken off.
    pub(crate) fn without_value(
        &self,
        offset: TextSize,
        hir: &FileHir,
        held: Held,
        value: Spelled<'_>,
    ) -> Held {
        // Through `narrowed_union`, which takes a nested operand apart in turn: a docblock's
        // `'sea'|'road'|int` is written `'sea'|('road'|int)`, and the value may be a level down.
        self.narrowed_union(offset, hir, held, &|operand| {
            (!self
                .literal_of_held(hir, &operand.held)
                .is_some_and(|it| value.is(&it)))
            .then_some(operand.held)
        })
    }

    /// The value a held type is, when it is one value: a literal type written in this file or
    /// interned from another. See `FileHir::literal_type`.
    pub(crate) fn literal_of_held(&self, hir: &FileHir, held: &Held) -> Option<LiteralTy> {
        match held {
            Held::Written(id) => hir.literal_type(*id).cloned(),
            Held::Stored { ty, .. } => self.skeleton.types().literal_of(*ty).cloned(),
            _ => None,
        }
    }

    /// The value a string or int literal in the body spells, where it is written plainly enough to
    /// read exactly -- see `literal_text` -- or as an int small enough for lowering to have kept.
    pub(crate) fn literal_value<'t>(
        &'t self,
        hir: &FileHir,
        literal: ExprId,
    ) -> Option<Spelled<'t>> {
        match hir.expr(literal) {
            ExprData::Literal {
                kind: LiteralKind::String,
                ..
            } => Some(Spelled::String(self.literal_text(hir, literal)?)),
            ExprData::Literal {
                kind: LiteralKind::Int,
                int: Some(value),
                ..
            } => Some(Spelled::Int(i64::from(*value))),
            // Past what the expression's own field holds -- `3000000000` -- the value lowering
            // read is the one the written-values table keeps, so both readers spell it alike.
            ExprData::Literal {
                kind: LiteralKind::Int,
                int: None,
                ..
            } => match hir.literal_type(hir.value_written(literal)?)? {
                phrost_model::LiteralTy::Int(value) => Some(Spelled::Int(*value)),
                _ => None,
            },
            // The lexer has no negative literal: `-1` is a sign over a `1`.
            ExprData::Signed { value, negated, .. } => match self.literal_value(hir, *value)? {
                Spelled::Int(value) => Some(Spelled::Int(if *negated { -value } else { value })),
                Spelled::String(_) => None,
            },
            _ => None,
        }
    }
}

/// A value a body literal spells, borrowed from the text it was read off.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Spelled<'t> {
    String(&'t str),
    Int(i64),
}

impl Spelled<'_> {
    /// As a docblock writes the value: `'up'`, `3`.
    pub(crate) fn render(self) -> String {
        match self {
            Self::String(text) => format!("'{}'", text.replace('\'', "\\'")),
            Self::Int(value) => value.to_string(),
        }
    }

    /// Whether a literal type is exactly this value -- and so nothing else is left of it once the
    /// value is ruled out. A range is never one value, whatever it holds.
    pub(crate) fn is(self, literal: &LiteralTy) -> bool {
        match (self, literal) {
            (Self::String(text), LiteralTy::String(name)) => name.as_str() == text,
            (Self::Int(value), LiteralTy::Int(other)) => value == *other,
            _ => false,
        }
    }

    /// Whether this value is among those a literal type stands for: the value itself, or an int
    /// inside a range.
    pub(crate) fn fits(self, literal: &LiteralTy) -> bool {
        match self {
            Self::Int(value) => literal.admits_int(value),
            Self::String(_) => self.is(literal),
        }
    }
}
