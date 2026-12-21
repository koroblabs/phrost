//! Creating the class, interface or trait a name reaches for and nothing declares.
//!
//! The other repair for `undefined-type`, beside the import: where the file goes is
//! [`planned_class`](phrost_view::IndexView::planned_class), and what it declares is read off the
//! place the name is written.
//!
//! Never preferred: the name may as well be a typo, and only a person knows which.

use phrost_model::{TextSize, short_name};
use phrost_view::{NameReference, RequiredKind};

use super::{
    ActionKind, ActionSubject, CodeAction, NewFile, Offer, SubjectSites,
    new_file::{PhpFile, Style},
};
use crate::context::{CompletionContext, NamePlace, TypePlace};
use crate::diagnostics::name::UNDEFINED_TYPE;

pub(super) struct CreateClass;

/// What the new file declares.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Declared {
    Class,
    Interface,
    Trait,
    Exception,
    Attribute,
}

/// What one place a name is written says about it.
#[derive(Clone, Copy, Default)]
struct Written {
    /// `None` where the place would do for any class.
    declared: Option<Declared>,
    in_use_line: bool,
}

impl Offer for CreateClass {
    fn kind(&self) -> ActionKind {
        ActionKind::QuickFix
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::WrittenName
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        // As for the import: below a parse break the name may be declared or imported by what
        // recovery dropped.
        let broke_at = view
            .syntax_problems()
            .iter()
            .map(|problem| problem.range.start())
            .min();
        let mut offered: Vec<String> = Vec::new();

        for reference in sites.names() {
            if reference.resolved.is_some()
                || reference.in_docblock
                || reference.existence_tested
                || broke_at.is_some_and(|broke| broke < reference.range.end())
            {
                continue;
            }
            let Some(planned) = view.planned_class(reference) else {
                continue;
            };
            if offered.contains(&planned.fqn) {
                continue;
            }
            offered.push(planned.fqn.clone());

            let (declared, written_at) = Self::declared_by(sites, reference, &planned.fqn);
            let name = short_name(&planned.fqn);
            let namespace = planned
                .fqn
                .rsplit_once('\\')
                .map(|(namespace, _)| namespace);
            let style = Style::named(view.house_style());
            let (keyword, header, summary) = match declared {
                Declared::Interface => (
                    "interface",
                    format!("interface {name}"),
                    format!("Defines the {name} interface."),
                ),
                Declared::Trait => (
                    "trait",
                    format!("trait {name}"),
                    format!("Provides the {name} trait."),
                ),
                Declared::Exception => (
                    "class",
                    format!("class {name} extends \\RuntimeException"),
                    format!("Defines the {name} exception."),
                ),
                Declared::Attribute => (
                    "class",
                    format!("#[\\Attribute]\nclass {name}"),
                    format!("Defines the {name} attribute."),
                ),
                Declared::Class => (
                    "class",
                    format!("class {name}"),
                    format!("Defines the {name} class."),
                ),
            };
            // An exception keeps the constructor it inherits, which takes the message.
            let parameters = match declared {
                Declared::Class | Declared::Attribute => {
                    view.constructor_parameters(written_at, &planned.fqn)
                }
                _ => Vec::new(),
            };
            let members: Vec<String> = (!parameters.is_empty())
                .then(|| style.promoting_constructor(name, &parameters))
                .into_iter()
                .collect();
            let text = PhpFile {
                strict_types: planned.strict_types,
                namespace,
                imports: &[],
                summary,
                header,
                members: &members,
            }
            .written(style);

            out.push(CodeAction {
                title: format!("Create {keyword} {name}"),
                edits: Vec::new(),
                preferred: false,
                kind: ActionKind::QuickFix,
                fixes: Some(UNDEFINED_TYPE),
                elsewhere: Vec::new(),
                creates: Some(NewFile {
                    path: planned.path,
                    text,
                }),
            });
        }
    }
}

impl CreateClass {
    /// What to declare for `reference`, and the range of the name a constructor is read at. A
    /// `use` line says nothing by itself, so the places the file writes the same class answer.
    fn declared_by(
        sites: &SubjectSites<'_, '_>,
        reference: &NameReference,
        fqn: &str,
    ) -> (Declared, phrost_model::TextRange) {
        let written = Self::written(sites, reference);
        if !written.in_use_line {
            return (written.declared.unwrap_or(Declared::Class), reference.range);
        }
        let view = sites.view();
        let others = || {
            sites.all_names().iter().filter(|other| {
                other.range != reference.range
                    && view
                        .full_name_of(other)
                        .is_some_and(|name| name.eq_ignore_ascii_case(fqn))
            })
        };
        let declared = others()
            .find_map(|other| Self::written(sites, other).declared)
            .unwrap_or(Declared::Class);
        let constructed = others()
            .find(|other| !view.constructor_parameters(other.range, fqn).is_empty())
            .map_or(reference.range, |other| other.range);
        (declared, constructed)
    }

    fn written(sites: &SubjectSites<'_, '_>, reference: &NameReference) -> Written {
        let view = sites.view();
        if let Some(required) = view.required_kind(reference.range) {
            return Written {
                declared: Some(match required {
                    RequiredKind::Interface => Declared::Interface,
                    RequiredKind::Trait => Declared::Trait,
                }),
                in_use_line: false,
            };
        }
        let end: TextSize = reference.range.end();
        let Some(code) = view.code_text_before(end) else {
            return Written::default();
        };
        let declared = match CompletionContext::at(&code, end) {
            Some(CompletionContext::Import { .. }) => {
                return Written {
                    declared: None,
                    in_use_line: true,
                };
            }
            Some(CompletionContext::Name { place, .. }) => match place {
                NamePlace::Type(TypePlace::Catch) => Some(Declared::Exception),
                NamePlace::Attribute => Some(Declared::Attribute),
                NamePlace::New => Self::thrown(&code, reference).then_some(Declared::Exception),
                _ => None,
            },
            _ => None,
        };
        Written {
            declared,
            in_use_line: false,
        }
    }

    /// Whether the `new` before the name is what a `throw` throws.
    fn thrown(code: &str, reference: &NameReference) -> bool {
        let before = code
            .get(..usize::from(reference.range.start()))
            .unwrap_or_default()
            .trim_end()
            .trim_end_matches('\\')
            .trim_end()
            .to_ascii_lowercase();
        before
            .strip_suffix("new")
            .is_some_and(|before| before.trim_end().ends_with("throw"))
    }
}
