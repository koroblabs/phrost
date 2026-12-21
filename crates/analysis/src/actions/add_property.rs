//! Declaring the property an access reaches for and its class does not declare.
//!
//! The sibling of [`super::add_method`], for `undefined-property` on the project's own class.
//! What the declaration says is [`missing_property`](phrost_view::IndexView::missing_property);
//! this places it -- after the class's last property, or first in the body when it has none --
//! and refuses when the class's name no longer stands where the index says.
//!
//! A property created by assigning to it is deprecated since PHP 8.2 -- `Creation of dynamic
//! property A::$x is deprecated`, measured on 8.5 -- so for a write this is the repair rather than a
//! tidying. Not preferred and not
//! [`super::Offer::unattended`], for the reason the method fix is not: the other repair is a typo.

use phrost_model::{TextRange, TextSize, Visibility};
use phrost_view::missing_property::MissingProperty;

use super::{
    ActionKind, ActionSubject, CodeAction, FileEdits, Offer, OtherFile, SubjectSites, TextEdit,
    add_method::AddMissingMethod,
};
use crate::diagnostics::member::UNDEFINED_PROPERTY;

pub(super) struct AddMissingProperty;

impl Offer for AddMissingProperty {
    fn kind(&self) -> ActionKind {
        ActionKind::QuickFix
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::MemberAccess
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        for access in sites.accesses() {
            let Some(property) = view.missing_property(access) else {
                continue;
            };
            // A `property_exists` guard says the author knows it may be absent; the check is
            // quiet there, and so is this.
            if view.member_existence_checked(access.range.start(), access.name.as_str()) {
                continue;
            }
            let here = Some(property.file) == view.current_file_id();
            let Some(text) = AddMissingMethod::text_of(sites, property.file) else {
                continue;
            };
            let Some(edit) = Self::written(&text, &property) else {
                continue;
            };
            out.push(CodeAction {
                title: format!(
                    "Add property ${} to {}",
                    property.name,
                    phrost_model::short_name(property.class.as_str())
                ),
                edits: match here {
                    true => vec![edit.clone()],
                    false => Vec::new(),
                },
                preferred: false,
                kind: ActionKind::QuickFix,
                fixes: Some(UNDEFINED_PROPERTY),
                elsewhere: match here {
                    true => Vec::new(),
                    false => vec![FileEdits {
                        file: OtherFile::Indexed(property.file),
                        edits: vec![edit],
                    }],
                },
                creates: None,
            });
        }
    }
}

impl AddMissingProperty {
    /// The edit that declares `property` in `text`, the file declaring its class -- or `None` when
    /// that text no longer reads as the index says it does.
    fn written(text: &str, property: &MissingProperty) -> Option<TextEdit> {
        let slice =
            |range: TextRange| text.get(usize::from(range.start())..usize::from(range.end()));
        let short = phrost_model::short_name(property.class.as_str());
        if !slice(property.class_name_range)?.eq_ignore_ascii_case(short) {
            return None;
        }
        let class_end = usize::from(property.class_range.end());
        let closes = text.get(..class_end)?.rfind('}')?;
        // Between a class's name and its body PHP writes only `extends`, `implements` and the names
        // they take, none of which can hold a brace.
        let name_end = usize::from(property.class_name_range.end());
        let opens = name_end + text.get(name_end..closes)?.find('{')?;

        let class_indent =
            AddMissingMethod::indent_at(text, usize::from(property.class_name_range.start()));
        let inside = match property.last_property.or(property.first_member) {
            Some(member) => AddMissingMethod::indent_at(text, usize::from(member.start())),
            None => match class_indent.contains('\t') {
                true => format!("{class_indent}\t"),
                false => format!("{class_indent}    "),
            },
        };
        let declaration = format!(
            "{inside}{}{} {};",
            match property.visibility {
                Visibility::Public => "public",
                Visibility::Protected => "protected",
                Visibility::Private => "private",
            },
            match property.is_static {
                true => " static",
                false => "",
            },
            property.declared
        );

        let at = |offset: usize| TextSize::try_from(offset).ok();
        match (property.last_property, property.first_member) {
            (Some(last), _) if usize::from(last.end()) <= closes => {
                Some(TextEdit::insert(last.end(), format!("\n{declaration}")))
            }
            (Some(_), _) => None,
            // First in a body that holds something else, with a blank line before what follows.
            (None, Some(_)) => Some(TextEdit::insert(
                at(opens + 1)?,
                format!("\n{declaration}\n"),
            )),
            // In place of whatever separates the two braces of an empty body -- see `add_method`.
            (None, None) => {
                let after = text[..closes].rfind(|ch: char| !ch.is_whitespace())? + 1;
                Some(TextEdit::replace(
                    TextRange::new(at(after)?, at(closes)?),
                    format!("\n{declaration}\n{class_indent}"),
                ))
            }
        }
    }
}
