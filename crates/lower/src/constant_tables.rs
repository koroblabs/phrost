//! A constant's table whose values are tables themselves.
//!
//! `const STATUS = [0 => ['name' => 'Success', 'severity' => 1], ...]` and `const BODY =
//! ['individual' => [1 => '...'], 'joint' => [...]]` are how a lookup of records is written, and
//! the flat reading in `constant_values` gave every row the plain `array`: `self::STATUS[$code]`
//! said nothing about its `name`, and `foreach (self::PAIRS as [$label, $weight])` typed neither.
//! A nested literal is read by the same rules as the outer one -- a uniform table or a sealed shape
//! -- and rows agree when they read as the same type.
//!
//! Bounded, because a constant's type is kept for every declaration in `vendor/` too: a nested
//! table is read only inside a table of at most [`NESTED_ENTRIES`] rows and [`MAX_DEPTH`] levels
//! down. Past either, the row is the plain `array` it was.

use mago_syntax::cst::Expression;
use phrost_hir::{TypeRefData, TypeRefId};
use phrost_model::BuiltinTy;

use crate::lowerer::Lowerer;

/// How many levels below the constant a nested literal is still read.
const MAX_DEPTH: u8 = 2;
/// The depth that reads no nested table at all -- the flat reading.
pub(crate) const FLAT: u8 = MAX_DEPTH;
/// The most rows a table may have for its rows to be read as tables.
const NESTED_ENTRIES: usize = 64;

/// What one value of a constant's table is.
#[derive(Clone, Copy)]
pub(crate) enum TableValue {
    Builtin(BuiltinTy),
    Table(TypeRefId),
}

impl Lowerer<'_, '_> {
    /// One value of a table at `depth`, among `entries` rows.
    pub(crate) fn table_value(
        &mut self,
        value: &Expression<'_>,
        depth: u8,
        entries: usize,
    ) -> Option<TableValue> {
        if Self::is_array_literal(value) && depth < MAX_DEPTH && entries <= NESTED_ENTRIES {
            return Some(match self.table_type_at(value, depth + 1) {
                Some(table) => TableValue::Table(table),
                None => TableValue::Builtin(BuiltinTy::Array),
            });
        }
        Self::builtin_of_value(value).map(TableValue::Builtin)
    }

    fn is_array_literal(value: &Expression<'_>) -> bool {
        match value {
            Expression::Array(_) | Expression::LegacyArray(_) => true,
            Expression::Parenthesized(inner) => Self::is_array_literal(inner.expression),
            _ => false,
        }
    }

    /// Whether two values of one table are the same type.
    pub(crate) fn same_table_value(&self, a: TableValue, b: TableValue) -> bool {
        match (a, b) {
            (TableValue::Builtin(a), TableValue::Builtin(b)) => a == b,
            (TableValue::Table(a), TableValue::Table(b)) => self.same_type_ref(a, b),
            _ => false,
        }
    }

    /// Two types built here, compared by what they say rather than by where they were allocated.
    /// Only the forms a table reads as; anything else -- a class a `::class` table names -- is the
    /// same only as itself.
    fn same_type_ref(&self, a: TypeRefId, b: TypeRefId) -> bool {
        if a == b {
            return true;
        }
        let same_lists = |a: &[TypeRefId], b: &[TypeRefId]| {
            a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| self.same_type_ref(a, b))
        };
        match (self.builder.type_ref(a), self.builder.type_ref(b)) {
            (TypeRefData::Builtin(a), TypeRefData::Builtin(b)) => a == b,
            (
                TypeRefData::Generic {
                    base: base_a,
                    args: args_a,
                    non_empty: non_empty_a,
                },
                TypeRefData::Generic {
                    base: base_b,
                    args: args_b,
                    non_empty: non_empty_b,
                },
            ) => {
                non_empty_a == non_empty_b
                    && self.same_type_ref(*base_a, *base_b)
                    && same_lists(
                        self.builder.type_ref_list(*args_a),
                        self.builder.type_ref_list(*args_b),
                    )
            }
            (
                TypeRefData::Shape {
                    fields: fields_a,
                    open: open_a,
                    list: list_a,
                },
                TypeRefData::Shape {
                    fields: fields_b,
                    open: open_b,
                    list: list_b,
                },
            ) => {
                open_a == open_b
                    && list_a == list_b
                    && same_lists(
                        self.builder.type_ref_list(*fields_a),
                        self.builder.type_ref_list(*fields_b),
                    )
            }
            (
                TypeRefData::ShapeField {
                    key: key_a,
                    optional: optional_a,
                    ty: ty_a,
                },
                TypeRefData::ShapeField {
                    key: key_b,
                    optional: optional_b,
                    ty: ty_b,
                },
            ) => key_a == key_b && optional_a == optional_b && self.same_type_ref(*ty_a, *ty_b),
            _ => false,
        }
    }
}
