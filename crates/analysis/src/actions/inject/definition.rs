//! The service definition that hands a class its constructor's arguments, with one more.
//!
//! Refused for a list whose length is not the constructor's: a definition that has already come
//! apart from its class is not one to append to.

use std::{path::Path, sync::Arc};

use phrost_model::{Name, TextRange, TextSize};
use phrost_view::{DefinitionFileRule, services::Service};

use super::super::{FileEdits, OtherFile, SubjectSites, TextEdit};
use crate::container_definition::{Arguments, Definition};

/// The edits that hand `service` to every definition of `class`, after the `takes` arguments each
/// one already lists.
///
/// Empty where the container works the arguments out for itself. `None` when a definition cannot
/// be extended, or none of the places naming the class is one.
pub(super) fn handing(
    sites: &SubjectSites<'_, '_>,
    class: &Name,
    named: &[(Arc<Path>, TextRange)],
    rule: &DefinitionFileRule,
    takes: usize,
    service: &Service,
) -> Option<Vec<FileEdits>> {
    let read = sites.other_files()?.0;
    let mut out: Vec<FileEdits> = Vec::new();
    let mut defined = false;
    for (path, range) in named {
        let file = OtherFile::Configuration(Arc::clone(path));
        let text = read(&file)?;
        // The index may be a moment behind the buffer.
        if !text
            .get(usize::from(range.start())..usize::from(range.end()))?
            .trim_start_matches('\\')
            .eq_ignore_ascii_case(class.as_str())
        {
            return None;
        }
        let Some(definition) = Definition::at(&text, usize::from(range.start()), rule) else {
            continue;
        };
        defined = true;
        let Some(edit) = handed(&definition, takes, &service.id, rule)? else {
            continue;
        };
        match out.iter_mut().find(|edits| edits.file == file) {
            Some(edits) => edits.edits.push(edit),
            None => out.push(FileEdits {
                file,
                edits: vec![edit],
            }),
        }
    }
    defined.then_some(out)
}

/// The edit that lists one more service, or `Some(None)` where nothing has to be listed.
fn handed(
    definition: &Definition<'_>,
    takes: usize,
    id: &str,
    rule: &DefinitionFileRule,
) -> Option<Option<TextEdit>> {
    let reference = format!("{}{id}", rule.reference);
    let at = |offset: usize| TextSize::try_from(offset).ok();
    let list = match definition.arguments(rule)? {
        Arguments::Automatic => return Some(None),
        Arguments::None { after, indent } => {
            if takes != 0 {
                return None;
            }
            return Some(Some(TextEdit::insert(
                at(after)?,
                format!(
                    "\n{}{}: ['{reference}']",
                    " ".repeat(indent),
                    rule.arguments
                ),
            )));
        }
        Arguments::Listed(list) => list,
    };
    if list.items.len() != takes {
        return None;
    }
    // Quoted the way the ones beside it are.
    let quote = match list.items.last() {
        Some(last) if last.starts_with('"') => '"',
        _ => '\'',
    };
    Some(Some(TextEdit::insert(
        at(list.after)?,
        format!("{}{quote}{reference}{quote}{}", list.before, list.behind),
    )))
}
