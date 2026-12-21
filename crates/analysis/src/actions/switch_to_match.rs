//! Writing a `switch` that only picks a value as a `match`.
//!
//! Which ones mean the same either way is
//! [`switch_conversion_at`](phrost_view::IndexView::switch_conversion_at).

use super::{ActionKind, ActionSubject, CodeAction, Offer, SubjectSites, TextEdit};

pub(super) struct ConvertToMatch;

impl Offer for ConvertToMatch {
    fn kind(&self) -> ActionKind {
        ActionKind::Refactor
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::Expression
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let Some(found) = sites.view().switch_conversion_at(sites.at()) else {
            return;
        };
        out.push(CodeAction {
            title: "Convert to match".to_owned(),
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
