//! A write into a property declared only by an `@property` tag, judged against the tag -- and, for
//! a model whose table the project's migrations describe, against the column.
//!
//! A typed property is checked by PHP on every write, so `crates/view/src/assignments.rs` reports
//! what cannot fit as the `TypeError` it is. An `@property` is different: the write goes to
//! `__set`, PHP enforces nothing, and what the tag says is a claim about what the class does with
//! the value. So these are warnings, and each is shaped by who is likely to be wrong.
//!
//! # A plain class with `__set`
//!
//! The tag is the only statement of what the property takes, so the judgement is the typed
//! property's: a value no value of the tag's type can be, a `null` it does not admit, and a `false`
//! that would be stored where a string or a number was meant.
//!
//! # A model, which PHPStan cannot tell apart
//!
//! A model's attributes go through its casts and mutators, so a string written to an attribute the
//! tag calls `Carbon` is how a date is set, not a mistake -- a type contradiction there says nothing
//! about the code, and is not reported. What survives every cast is `null` and `false`. And for
//! `null` the migrations know better than the tag:
//!
//! - the column is `NOT NULL`: the write fails at the database on save, whatever the tag says, and
//!   the finding names the column;
//! - the column is nullable: the write is fine and the *tag* is wrong. Reporting every write would
//!   be one mistake reported at each place that is right, so the writes stay quiet and
//!   [`IndexView::doc_properties_omitting_null`] reports the tag once, where it is fixed.
//!
//! A mutator (`setTitleAttribute`, or a `title()` accessor-mutator) can take anything, so an
//! attribute with one is left alone.

use phrost_body::AssignmentTarget;
use phrost_hir::FileHir;
use phrost_model::{BuiltinTy, Name, TextRange, TextSize, Visibility};
use phrost_sema::MemberKind;
use phrost_ty::{TypeId, compat::Fit};

use crate::compat::Expectation;
use crate::references::SentinelReach;
use crate::resolve::Held;
use crate::variables::Naming;
use crate::view::{FOLLOW_LIMIT, IndexView};

/// What is wrong with one write into an `@property`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DocPropertyProblem {
    /// No value of the tag's type can be what is written, or it may be a `null` the tag does not
    /// admit, on a class whose tag is the only word on it.
    Contradicts { given: String },
    /// It may be `false`, where the tag takes neither it nor a `bool`.
    MayBeFalse,
    /// It may be `null`, into a column the migrations leave `NOT NULL`.
    NullIntoNotNullColumn { table: String },
}

/// One write into an `@property` that the class or its table cannot take.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DocPropertyWrite {
    /// The value as written.
    pub range: TextRange,
    pub class: Name,
    pub property: Name,
    /// The tag's type, rendered.
    pub declared: String,
    pub problem: DocPropertyProblem,
}

/// An `@property` whose type never holds `null`, on a model whose column is nullable.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DocPropertyOmittingNull {
    /// The property's name inside the tag.
    pub range: TextRange,
    pub property: Name,
    pub table: String,
    /// The tag's type, rendered.
    pub declared: String,
}

/// The `@property` one write is aimed at.
struct Tagged {
    class: Name,
    property: Name,
    ty: TypeId,
}

impl IndexView<'_> {
    /// Every write in the current file into an `@property` that its class or its table cannot take.
    pub fn doc_property_writes(&self) -> Vec<DocPropertyWrite> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        let types = self.skeleton.types();
        let mut out = Vec::new();

        for site in phrost_body::assignment_sites(hir) {
            let Some(path) = &site.value else {
                continue;
            };
            let Some(tagged) = self.tagged_property(hir, &site) else {
                continue;
            };
            let at = site.value_range.start();
            let Some(held) = self.resolve_path(at, hir, path, FOLLOW_LIMIT) else {
                continue;
            };
            let Some(problem) = self.doc_property_problem(at, hir, &site, &tagged, &held) else {
                continue;
            };
            out.push(DocPropertyWrite {
                range: site.value_range,
                class: tagged.class,
                property: tagged.property,
                declared: types.render_qualified(tagged.ty),
                problem,
            });
        }
        out
    }

    fn doc_property_problem(
        &self,
        at: TextSize,
        hir: &FileHir,
        site: &phrost_body::AssignmentSite,
        tagged: &Tagged,
        held: &Held,
    ) -> Option<DocPropertyProblem> {
        let expected = Expectation::Stored(tagged.ty);
        let null = self.null_reach_of(hir, held) != SentinelReach::Impossible
            && !self.expectation_admits(hir, expected, BuiltinTy::Null);
        let false_ = self.false_reach_of(hir, held) != SentinelReach::Impossible
            && !self.expectation_admits(hir, expected, BuiltinTy::False);

        if let Some(table) = self.model_table(tagged.class.as_str()) {
            if self.has_a_mutator(tagged.class.as_str(), tagged.property.as_str()) {
                return None;
            }
            if null {
                return match self.model_column(tagged.class.as_str(), tagged.property.as_str()) {
                    Some(column) if column.nullable => None,
                    Some(_) => Some(DocPropertyProblem::NullIntoNotNullColumn {
                        table: table.to_string(),
                    }),
                    // A column the migrations do not describe: the tag is all there is.
                    None => Some(DocPropertyProblem::Contradicts {
                        given: self.rendered(at, hir, held),
                    }),
                };
            }
            return false_.then_some(DocPropertyProblem::MayBeFalse);
        }

        if self.fit_written_value(at, hir, site.value_expr, held, expected) == Fit::Rejected {
            return Some(DocPropertyProblem::Contradicts {
                given: self.rendered(at, hir, held),
            });
        }
        (false_ && !null).then_some(DocPropertyProblem::MayBeFalse)
    }

    fn rendered(&self, at: TextSize, hir: &FileHir, held: &Held) -> String {
        self.render_held(at, hir, held, Naming::Short)
            .unwrap_or_else(|| "a value of another type".to_owned())
    }

    /// The `@property` an assignment writes, when it is one this can name.
    fn tagged_property(&self, hir: &FileHir, site: &phrost_body::AssignmentSite) -> Option<Tagged> {
        let AssignmentTarget::Property { receiver, name } = &site.target else {
            return None;
        };
        let at = site.target_range.start();
        let held = self.resolve_path(at, hir, receiver, FOLLOW_LIMIT)?;
        // A receiver that may be null is the null check's finding.
        if self.null_reach_of(hir, &held) != SentinelReach::Impossible {
            return None;
        }
        let class = self.owner_of_member(at, hir, &held, MemberKind::Property, name.as_str())?;
        let table = self.members(class.as_str());
        let member = table.find(MemberKind::Property, name.as_str())?;
        // Only a tag; and not `@property-read`, whose write is the visibility check's.
        if !member.row.from_docblock || member.row.set_visibility == Some(Visibility::Private) {
            return None;
        }
        let ty = member.row.effective_ty(self.skeleton.types())?;
        Some(Tagged {
            class,
            property: name.clone(),
            ty,
        })
    }

    /// Whether the model declares something that takes a write to `property` and may turn it
    /// into anything: `setTitleAttribute()`, or a `title()` accessor-mutator.
    fn has_a_mutator(&self, class: &str, property: &str) -> bool {
        let studly: String = property
            .split('_')
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                chars
                    .next()
                    .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                    .unwrap_or_default()
            })
            .collect();
        let table = self.members(class);
        let setter = format!("set{studly}Attribute");
        let mut camel = studly.clone();
        if let Some(first) = camel.get(..1).map(str::to_ascii_lowercase) {
            camel.replace_range(..1, &first);
        }
        table.find(MemberKind::Method, &setter).is_some()
            || table.find(MemberKind::Method, &camel).is_some()
    }

    /// Every `@property` of a model declared in the current file whose type never holds `null`,
    /// where the migrations leave its column nullable.
    pub fn doc_properties_omitting_null(&self) -> Vec<DocPropertyOmittingNull> {
        let Some(skeleton) = self
            .current_file()
            .and_then(|file| self.skeleton.file(file))
        else {
            return Vec::new();
        };
        let Some(hir) = self.current().map(|current| current.hir()) else {
            return Vec::new();
        };
        let types = self.skeleton.types();
        let mut out = Vec::new();
        for class in skeleton.classes() {
            let fqn = class.fqn();
            let Some(table) = self.model_table(fqn.as_str()) else {
                continue;
            };
            for member in class.members() {
                if member.kind != MemberKind::Property || !member.from_docblock {
                    continue;
                }
                let Some(ty) = member.effective_ty(types) else {
                    continue;
                };
                let Some(column) = self.model_column(fqn.as_str(), member.name.as_str()) else {
                    continue;
                };
                if !column.nullable
                    || self.expectation_admits(hir, Expectation::Stored(ty), BuiltinTy::Null)
                    || self.has_a_mutator(fqn.as_str(), member.name.as_str())
                {
                    continue;
                }
                out.push(DocPropertyOmittingNull {
                    range: member.name_range,
                    property: member.name.clone(),
                    table: table.to_string(),
                    declared: types.render_qualified(ty),
                });
            }
        }
        out
    }
}
