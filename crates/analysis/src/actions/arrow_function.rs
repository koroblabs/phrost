//! Writing a closure that only returns as an arrow function.
//!
//! Which closures mean the same either way is
//! [`arrow_conversion_at`](phrost_view::IndexView::arrow_conversion_at).

use super::{ActionKind, ActionSubject, CodeAction, Offer, SubjectSites, TextEdit};

pub(super) struct ConvertToArrowFunction;

impl Offer for ConvertToArrowFunction {
    fn kind(&self) -> ActionKind {
        ActionKind::Refactor
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::Expression
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let Some(found) = sites.view().arrow_conversion_at(sites.at()) else {
            return;
        };
        out.push(CodeAction {
            title: "Convert to an arrow function".to_owned(),
            edits: vec![TextEdit::replace(found.range, found.text)],
            // Nothing is wrong, and which form reads better is the author's.
            preferred: false,
            kind: ActionKind::Refactor,
            fixes: None,
            elsewhere: Vec::new(),
            creates: None,
        });
    }
}
