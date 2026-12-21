//! Taking a class's public methods out into an interface it then implements.
//!
//! What may be taken out, and what each method may say there, is
//! [`extracted_interface`](phrost_view::IndexView::extracted_interface); this lays the file out.

use super::{
    ActionKind, ActionSubject, CodeAction, NewFile, Offer, SubjectSites, TextEdit,
    new_file::{PhpFile, Style},
};

pub(super) struct ExtractInterface;

impl Offer for ExtractInterface {
    fn kind(&self) -> ActionKind {
        ActionKind::Refactor
    }

    fn needs_the_project(&self) -> bool {
        true
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::ClassDeclaration
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        let Some(found) = view.extracted_interface(sites.at()) else {
            return;
        };
        let style = Style::named(view.house_style());
        let members: Vec<String> = found
            .methods
            .iter()
            .map(|method| {
                let indent = match method.indent.is_empty() {
                    true => style.step(),
                    false => &method.indent,
                };
                let docblock = method
                    .docblock
                    .as_ref()
                    .map(|docblock| format!("{indent}{docblock}\n"))
                    .unwrap_or_default();
                format!("{docblock}{indent}{};", method.signature)
            })
            .collect();
        let text = PhpFile {
            strict_types: found.strict_types,
            namespace: found.namespace.as_deref(),
            imports: &found.imports,
            summary: format!("Defines the interface for {}.", found.class),
            header: format!("interface {}", found.name),
            members: &members,
        }
        .written(style);

        out.push(CodeAction {
            title: format!("Extract an interface from {}", found.class),
            edits: vec![TextEdit::insert(found.implements_at, found.implements)],
            preferred: false,
            kind: ActionKind::Refactor,
            fixes: None,
            elsewhere: Vec::new(),
            creates: Some(NewFile {
                path: found.path,
                text,
            }),
        });
    }
}
