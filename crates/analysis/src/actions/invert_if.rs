//! Asking an `if` the opposite question, with its branches the other way about.
//!
//! What that comes to is [`inverted_if_at`](phrost_view::IndexView::inverted_if_at).

use super::{ActionKind, ActionSubject, CodeAction, Offer, SubjectSites, TextEdit};

pub(super) struct InvertIf;

impl Offer for InvertIf {
    fn kind(&self) -> ActionKind {
        ActionKind::Refactor
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::Expression
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let Some(found) = sites.view().inverted_if_at(sites.at()) else {
            return;
        };
        out.push(CodeAction {
            title: "Invert if".to_owned(),
            edits: vec![TextEdit::replace(found.range, found.text)],
            preferred: false,
            kind: ActionKind::Refactor,
            fixes: None,
            elsewhere: Vec::new(),
            creates: None,
        });
    }
}
