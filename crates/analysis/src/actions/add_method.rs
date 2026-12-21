//! Adding the method a call reaches for and its class does not declare.
//!
//! The repair for `undefined-method` on the project's own class, which is the case where the call
//! is usually right and the class is what has not been written yet: a person types the call they
//! want and then goes to make it exist. What the method looks like is
//! [`missing_method`](phrost_view::IndexView::missing_method), which owns every judgement about
//! its parameters and whose class it may go in; this writes it.
//!
//! The class is usually in another file, read from the text the request supplies
//! ([`super::ActionRequest::other_files`]) -- and the class's name has to still stand where the
//! index says, or nothing is offered: an index a moment behind an edit must not aim an insertion
//! at whatever now sits at those bytes.
//!
//! # An empty body, on purpose
//!
//! As [`super::implement`] argues: nothing is invented inside the braces, and no return type is
//! claimed. The call stops being a fatal error, and what the method has to do is for the person to
//! write -- a generated `throw` would make the code lie about itself.
//!
//! Not preferred and not [`Offer::unattended`]: the other repair for the same finding is a typo in
//! the call, and only a person knows which one they made.

use phrost_model::{TextRange, TextSize, Visibility};
use phrost_view::missing_method::MissingMethod;

use super::{
    ActionKind, ActionSubject, CodeAction, FileEdits, Offer, OtherFile, SubjectSites, TextEdit,
};
use crate::diagnostics::member::UNDEFINED_METHOD;

pub(super) struct AddMissingMethod;

impl Offer for AddMissingMethod {
    fn kind(&self) -> ActionKind {
        ActionKind::QuickFix
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::MemberAccess
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        for access in sites.accesses() {
            let Some(method) = view.missing_method(access) else {
                continue;
            };
            // What the check stays quiet about is not repaired here either: a `method_exists`
            // guard says the author knows the method may be absent. Asked second, because it walks
            // the scope chain and only a call to a missing method gets this far.
            if view.member_existence_checked(access.range.start(), access.name.as_str()) {
                continue;
            }
            let here = Some(method.file) == view.current_file_id();
            let Some(text) = Self::text_of(sites, method.file) else {
                continue;
            };
            let Some(edit) = Self::written(&text, &method) else {
                continue;
            };
            out.push(CodeAction {
                title: format!(
                    "Add method {}() to {}",
                    method.name,
                    phrost_model::short_name(method.class.as_str())
                ),
                edits: match here {
                    true => vec![edit.clone()],
                    false => Vec::new(),
                },
                preferred: false,
                kind: ActionKind::QuickFix,
                fixes: Some(UNDEFINED_METHOD),
                elsewhere: match here {
                    true => Vec::new(),
                    false => vec![FileEdits {
                        file: OtherFile::Indexed(method.file),
                        edits: vec![edit],
                    }],
                },
                creates: None,
            });
        }
    }
}

impl AddMissingMethod {
    /// The edit that writes `method` into `text`, the file declaring its class -- or `None` when
    /// that text no longer reads as the index says it does.
    fn written(text: &str, method: &MissingMethod) -> Option<TextEdit> {
        let slice =
            |range: TextRange| text.get(usize::from(range.start())..usize::from(range.end()));
        let short = phrost_model::short_name(method.class.as_str());
        if !slice(method.class_name_range)?.eq_ignore_ascii_case(short) {
            return None;
        }
        let class_end = usize::from(method.class_range.end());
        let closes = text.get(..class_end)?.rfind('}')?;

        let class_indent = Self::indent_at(text, usize::from(method.class_name_range.start()));
        let inside = match method.last_member {
            Some(last) => Self::indent_at(text, usize::from(last.start())),
            None => match class_indent.contains('\t') {
                true => format!("{class_indent}\t"),
                false => format!("{class_indent}    "),
            },
        };
        let header = format!(
            "{}{} function {}({})",
            match method.visibility {
                Visibility::Public => "public",
                Visibility::Protected => "protected",
                Visibility::Private => "private",
            },
            match method.is_static {
                true => " static",
                false => "",
            },
            method.name,
            method.parameters.join(", ")
        );
        let declared = format!("{inside}{header}\n{inside}{{\n{inside}}}");

        match method.last_member {
            Some(last) if usize::from(last.end()) <= closes => {
                Some(TextEdit::insert(last.end(), format!("\n\n{declared}")))
            }
            Some(_) => None,
            // In place of whatever separates the two braces, so that `{}` and `{\n}` come out the
            // same -- see `implement`, which writes into an empty body the same way.
            None => {
                let opens = text[..closes].rfind(|ch: char| !ch.is_whitespace())? + 1;
                Some(TextEdit::replace(
                    TextRange::new(
                        TextSize::try_from(opens).ok()?,
                        TextSize::try_from(closes).ok()?,
                    ),
                    format!("\n{declared}\n{class_indent}"),
                ))
            }
        }
    }

    /// The text of `file` as the request has it: the buffer for the file asked about, and what
    /// the caller supplies for any other.
    pub(super) fn text_of(
        sites: &SubjectSites<'_, '_>,
        file: phrost_model::FileId,
    ) -> Option<std::sync::Arc<str>> {
        let view = sites.view();
        match Some(file) == view.current_file_id() {
            true => Some(view.current_text()?.into()),
            false => (sites.other_files()?.0)(&OtherFile::Indexed(file)),
        }
    }

    /// The whitespace a line opens with, for the line holding `offset`.
    pub(super) fn indent_at(text: &str, offset: usize) -> String {
        let start = text[..offset.min(text.len())]
            .rfind('\n')
            .map_or(0, |at| at + 1);
        text[start..]
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .collect()
    }
}
