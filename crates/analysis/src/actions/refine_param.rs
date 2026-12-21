//! Replacing a `@param array $rows` with what every caller of a private method passes.
//!
//! The parameter's half of [`super::refine_return`], and a rewrite for the same reason that one
//! is: the tag is true and a person wrote it, so this is a refactor, never preferred and never
//! [`Offer::unattended`]. What it writes comes from `Documentable::params`, which describes a
//! bare `array` only for a private method whose every call in its class agrees -- the one case
//! where the callers are known to be all of them.

use phrost_view::DocumentedDeclaration;

use super::{
    ActionKind, ActionSubject, CodeAction, Offer, SubjectSites, TextEdit, concerns,
    refine_return::WrittenReturn,
};
use crate::docblock::Docblock as ParsedDocblock;

pub(super) struct RefineParam;

impl Offer for RefineParam {
    fn kind(&self) -> ActionKind {
        ActionKind::Refactor
    }

    fn needs_the_project(&self) -> bool {
        true
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::Declaration
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        for declaration in sites.declarations() {
            Self::refinements(sites, declaration, out);
        }
    }
}

impl RefineParam {
    fn refinements(
        sites: &SubjectSites<'_, '_>,
        declaration: &DocumentedDeclaration,
        out: &mut Vec<CodeAction>,
    ) {
        let (view, at) = (sites.view(), sites.at());
        if !concerns(declaration.name_range, at) {
            return;
        }
        let Some(docblock) = &declaration.docblock else {
            return;
        };
        // The refusals `RefineReturn` makes, for its reasons.
        if view.user_facing_docblock(declaration.name.as_str()) {
            return;
        }
        let parsed = ParsedDocblock::parse(&docblock.text);
        if parsed.inherits() || view.documents_elsewhere(&parsed.prose) {
            return;
        }
        let Some(found) = sites.documentable() else {
            return;
        };
        for param in &found.params {
            let Some(shape) = &param.ty else {
                continue;
            };
            let Some(written) = WrittenReturn::param_in(docblock, param.name.as_str()) else {
                continue;
            };
            if !written.says_only_array() || written.says_only_array_as(shape) {
                continue;
            }
            let replacement = written.replacement(shape);
            out.push(CodeAction {
                title: format!("Say what callers pass for ${}", param.name),
                edits: vec![TextEdit::replace(written.range(docblock), replacement)],
                preferred: false,
                kind: ActionKind::Refactor,
                fixes: None,
                elsewhere: Vec::new(),
                creates: None,
            });
        }
    }
}
