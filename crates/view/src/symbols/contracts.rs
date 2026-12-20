//! What a declaration promises beyond what its signature can say.
//!
//! A method whose return type is `object`, or `array`, or `?Node`, and whose docblock says which
//! class, which element, or which branch of its own union a given call gets. Split from the member
//! lookup beside it because the two grow for different reasons: a new kind of *declaration* is an arm
//! in the lookup, and a new thing a docblock can promise is a contract and a reader for it.
//!
//! Everything here needs the *call* -- what it wrote, how many arguments, what the receiver was
//! written with -- which is what [`CallFacts`](super::CallFacts) carries and what separates these
//! from anything the declaration answers alone.

mod applying;
mod branch;
mod constructed;
mod containers;
mod literal;
mod returned;
mod settled;

use phrost_model::{Absence, BuiltinTy, Name};
use phrost_sema::{MemberKind, MemberProvenance};

use phrost_hir::FileHir;
use phrost_index::Forwarded;

use super::call::{argument_for, only_expression};
use super::{CallFacts, INHERIT_DEPTH, arguments_from};
use crate::references::SentinelReach;
use crate::resolve::HIERARCHY_DEPTH;
use crate::{
    resolve::{Held, RelativeScope},
    view::IndexView,
};

#[derive(Clone, Copy, Default)]
pub(crate) struct Shape {
    absent: Option<Absence>,
    many: bool,
}

impl Shape {
    fn of(absent: Option<Absence>, many: bool) -> Self {
        Self { absent, many }
    }

    /// The class, wrapped as the tag wrote it: the container first, then the sentinel over it.
    ///
    /// That order and not the other: `@return ?T[]` is "an array, or nothing", never "an array of
    /// things that may be nothing".
    fn around(self, held: Held) -> Held {
        let held = match self.many {
            true => Held::ListOf(Box::new(held)),
            false => held,
        };
        beside_the_sentinel(held, self.absent)
    }
}

/// A value with the sentinel its declaration also admitted put back beside it.
///
/// The one place a resolved [`Absence`] becomes a type, so the rule lives once: a `null` wraps and a
/// `false` stands as an operand. [`Held::one_of`] is what draws that line -- it lifts a null out into
/// a [`Held::Nullable`] and leaves a `false` in the union -- which is the same split the interned
/// union constructor makes one layer down, for the same reason. `false` is a value PHP hands back and
/// `null` is the absence of one, and a reader guards them differently.
fn beside_the_sentinel(held: Held, absent: Option<Absence>) -> Held {
    let Some(absent) = absent else {
        return held;
    };
    let mut operands = vec![held];
    if absent.admits_false() {
        operands.push(Held::Builtin(BuiltinTy::False));
    }
    if absent.admits_null() {
        operands.push(Held::Builtin(BuiltinTy::Null));
    }
    IndexView::one_of(operands)
}

/// What a catalog key turned out to name, for the two kinds of catalog a container has.
enum Named {
    Class(String),
    Shape(phrost_model::BuiltinTy),
}

/// Which branch a conditional settled on, or every branch a call may take where nothing did.
///
/// Several is not a failure to answer: the call is one of them, and read for this call each says
/// more than the declaration's own union can -- a template there stands for anything, and here for
/// whatever the argument is.
#[derive(Clone)]
pub(crate) enum Settled {
    One(phrost_sema::ReturnBranch),
    /// Any of these, which is what a call nothing settles gets: each branch read for this call.
    Any(Vec<phrost_sema::ReturnBranch>),
    /// Any of these, left unsettled because the argument the test asks about is a value nothing is
    /// known about -- `mixed`, or nothing resolved. See [`IndexView::held_of_settled`].
    Unknown(Vec<phrost_sema::ReturnBranch>),
}

impl Settled {
    /// One branch, or the several a call may take -- the same one twice being one.
    fn of(mut branches: Vec<phrost_sema::ReturnBranch>) -> Self {
        branches.dedup();
        match branches.as_slice() {
            [one] => Self::One(one.clone()),
            _ => Self::Any(branches),
        }
    }
}

impl IndexView<'_> {
    /// The declared type with a framework's non-null contract applied, when one is.
    ///
    /// Applied on the way *out* rather than at ingest, so the declaration keeps saying what it says:
    /// hover on `Connection::query()` still shows the `?StatementInterface` that is written there,
    /// and only the value the call produces is treated as the framework's contract describes it.
    ///
    /// Three gates in order of what they cost, because this runs for every member access in a file:
    /// the kind, then one array index for the nullability, then a hash of the name. The hierarchy is
    /// only walked for a nullable method whose name something has a contract for.
    pub(super) fn contracted(
        &self,
        class_fqn: &str,
        kind: MemberKind,
        name: &str,
        ty: phrost_ty::TypeId,
    ) -> phrost_ty::TypeId {
        // The twin that answers "what did a contract decide" reads the declaration as written, so
        // that the ordinary checks speak where a contract had silenced them.
        if self.contracts == crate::view::Contracts::Lifted {
            return ty;
        }
        if kind != MemberKind::Method {
            return ty;
        }
        let Some((sentinel, without)) = self.sentinel_taken_off(ty) else {
            return ty;
        };

        let contracted = self
            .skeleton
            .returns()
            .unproduced_declarers(name, sentinel)
            .any(|declarer| {
                class_fqn.eq_ignore_ascii_case(declarer)
                    || self.descends_from(class_fqn, declarer, HIERARCHY_DEPTH)
            });

        match contracted {
            true => {
                self.contract_applied.set(true);
                without
            }
            false => ty,
        }
    }

    /// The sentinel a type admits and the id of what is left once it is taken off.
    ///
    /// Two shapes, because the type table stores the two sentinels differently: a null is lifted
    /// into a [`phrost_ty::TypeRef::Nullable`] wrapper, and a `false` stays an operand of a union.
    ///
    /// A union of exactly two, and that is a limit rather than a choice: what is left has to *have*
    /// an id, and for two operands the survivor already does. Taking one out of three would mean
    /// interning a new union, and this side of the index is read-only. `PDOStatement|false` and
    /// `int|false` -- every shape this contract is written for -- are two.
    fn sentinel_taken_off(&self, ty: phrost_ty::TypeId) -> Option<(BuiltinTy, phrost_ty::TypeId)> {
        match *self.skeleton.types().get(ty) {
            phrost_ty::TypeRef::Nullable(inner) => Some((BuiltinTy::Null, inner)),
            phrost_ty::TypeRef::Union(operands) => {
                let types = self.skeleton.types();
                let [left, right] = types.operands(operands) else {
                    return None;
                };
                let sentinel = |id| match types.get(id) {
                    phrost_ty::TypeRef::Builtin(builtin @ (BuiltinTy::Null | BuiltinTy::False)) => {
                        Some(*builtin)
                    }
                    _ => None,
                };
                match (sentinel(*left), sentinel(*right)) {
                    (Some(found), None) => Some((found, *right)),
                    (None, Some(found)) => Some((found, *left)),
                    // Two sentinels and nothing else, or neither: no contract can be about it.
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// The text inside a single- or double-quoted literal with nothing to interpolate or escape.
fn unquoted(written: &str) -> Option<&str> {
    let inner = written
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .or_else(|| {
            written
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
        })?;
    (!inner.contains(['\\', '$', '\'', '"'])).then_some(inner)
}

/// Whether an argument is an array literal that plainly holds something: one element written as
/// itself rather than spread from another array, which may be empty.
///
/// The one non-emptiness the written code states outright rather than declares -- a declared
/// `non-empty-list<V>` is [`IndexView::declared_non_empty`]'s. `array_key_first(['one' => 1])` read
/// as `string|int|null`, and the `strlen()` around it was reported for a null that cannot arrive.
fn holds_an_element(hir: &FileHir, written: phrost_hir::ExprId) -> bool {
    let phrost_hir::body::ExprData::ArrayLiteral { elements, .. } = hir.expr(written) else {
        return false;
    };
    hir.expr_list(*elements).iter().any(|element| {
        !matches!(
            hir.expr(*element),
            phrost_hir::body::ExprData::ArrayElement {
                kind: phrost_hir::body::ArrayElementKind::Spread,
                ..
            }
        )
    })
}

/// Whether a string's text passes a string test: holds anything, and -- for `non-falsy-string` --
/// is not the one other falsy string, `'0'`.
pub(super) fn string_holds(written: &str, falsy_too: bool) -> bool {
    let wanted = match falsy_too {
        true => BuiltinTy::NonFalsyString,
        false => BuiltinTy::NonEmptyString,
    };
    BuiltinTy::string_holding(written.as_bytes()).string_rank() >= wanted.string_rank()
}
