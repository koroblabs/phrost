//! Writes into an `@property`, and an `@property` that says less than its column -- see
//! `phrost_view::doc_property_writes` for which of the two is reported where, and why a model is
//! judged against its migrations rather than its tag.

use phrost_view::{IndexView, doc_property_writes::DocPropertyProblem};

use super::{Check, Diagnostic, Severity};

pub(crate) const DOC_PROPERTY_ASSIGNMENT: &str = "doc-property-assignment";
pub(crate) const NULL_INTO_NOT_NULL_COLUMN: &str = "null-into-not-null-column";
pub(crate) const DOC_PROPERTY_OMITS_NULL: &str = "doc-property-omits-null";

/// A write the `@property` tag, or the table under a model, cannot take.
///
/// A warning however certain: the write goes to `__set`, which PHP does not check against a
/// comment.
pub(super) struct DocPropertyWrite;

impl Check for DocPropertyWrite {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.doc_property_writes() {
            let (code, message) = match &found.problem {
                DocPropertyProblem::Contradicts { given } => (
                    DOC_PROPERTY_ASSIGNMENT,
                    format!(
                        "{}::${} is documented as {}, and this is {given}",
                        found.class, found.property, found.declared
                    ),
                ),
                DocPropertyProblem::MayBeFalse => (
                    DOC_PROPERTY_ASSIGNMENT,
                    format!(
                        "{}::${} is documented as {}, and this may be false",
                        found.class, found.property, found.declared
                    ),
                ),
                DocPropertyProblem::NullIntoNotNullColumn { table } => (
                    NULL_INTO_NOT_NULL_COLUMN,
                    format!(
                        "this may be null, and the {} column of {table} is NOT NULL",
                        found.property
                    ),
                ),
            };
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code,
                message,
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[DOC_PROPERTY_ASSIGNMENT, NULL_INTO_NOT_NULL_COLUMN]
    }

    fn about(&self) -> &'static str {
        "A write into an `@property` of a value its documented type cannot take, or a \
         possible null into a column the migrations declare NOT NULL."
    }
}

/// An `@property` on a model whose type never holds `null`, over a nullable column: every read of
/// it is unchecked for the null the database hands back, and every write of `null` is right.
pub(super) struct DocPropertyOmitsNull;

impl Check for DocPropertyOmitsNull {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        for found in view.doc_properties_omitting_null() {
            out.push(Diagnostic {
                range: found.range,
                severity: Severity::Warning,
                code: DOC_PROPERTY_OMITS_NULL,
                message: format!(
                    "${} is documented as {}, and the {} column of {} is nullable",
                    found.property, found.declared, found.property, found.table
                ),
                unnecessary: false,
                deprecated: false,
            });
        }
    }

    fn codes(&self) -> &'static [&'static str] {
        &[DOC_PROPERTY_OMITS_NULL]
    }

    fn about(&self) -> &'static str {
        "An `@property` on a model whose type never holds null over a nullable column, \
         so reads go unchecked for the null the database returns."
    }
}
