//! What one file has to change: the calls it makes, and the declaration if it is there.

use phrost_model::{FileId, TextRange, TextSize};
use phrost_view::{ImportEdit, IndexView};

use super::{plan::InlinePlan, written::Writer};
use crate::{
    ChangeRefused, ReferenceTarget, TextEdit, project_plan::calls_on_unknown,
    references::references_in,
};

/// One file's part of an inlining.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InlinedIn {
    pub file: FileId,
    pub edits: Vec<TextEdit>,
    pub(super) calls: usize,
    /// Calls to the name on a receiver of no known class.
    pub(super) unseen: usize,
    /// Arguments that call something and are now evaluated after a property the body reads.
    pub(super) after_reads: usize,
    /// Comments that name the method.
    pub(super) mentions: usize,
    /// Whether the class calls a method by a name worked out as it runs.
    pub(super) computes_a_name: bool,
}

impl InlinedIn {
    pub(super) fn of(file: FileId) -> Self {
        Self {
            file,
            edits: Vec::new(),
            calls: 0,
            unseen: 0,
            after_reads: 0,
            mentions: 0,
            computes_a_name: false,
        }
    }
}

impl InlinePlan {
    pub(super) fn inlined_in(
        &self,
        view: &IndexView<'_>,
    ) -> Result<Option<InlinedIn>, ChangeRefused> {
        let (Some(file), Some(text)) = (view.current_file_id(), view.current_text()) else {
            return Ok(None);
        };
        let is_home = file == self.file;
        let mut out = InlinedIn::of(file);
        out.computes_a_name = is_home && self.container.is_some() && view.calls_a_computed_name();
        let reached = references_in(view, &self.target);
        let imports = match &self.target {
            ReferenceTarget::Function(fqn) => view.function_imports_of(fqn.as_str()),
            _ => Vec::new(),
        };
        let mut places = Vec::new();
        for &at in &reached {
            let in_a_comment = view.is_in_a_comment(at.start());
            if is_home && self.method.declaration.contains_range(at) {
                if at != self.name_range && !in_a_comment {
                    return Err(ChangeRefused::here(view, at, "It calls itself."));
                }
            } else if in_a_comment {
                out.mentions += 1;
            } else if imports.contains(&at) {
                let Some(line) = whole_line(text, at) else {
                    return Err(ChangeRefused::here(
                        view,
                        at,
                        "This `use` line imports more than the function that goes.",
                    ));
                };
                out.edits.push(TextEdit::replace(line, ""));
            } else if let Some(place) = view.call_place(at) {
                places.push((at, place));
            } else {
                return Err(ChangeRefused::here(
                    view,
                    at,
                    format!(
                        "`{}()` is named here rather than called, and what would call it then \
                         cannot be seen.",
                        self.name
                    ),
                ));
            }
        }
        if self.container.is_some() {
            out.unseen = calls_on_unknown(view, &self.name, &reached);
        }
        if let Some((at, _)) = places.first()
            && view.is_template()
        {
            return Err(ChangeRefused::here(view, *at, "A template calls it."));
        }

        // Innermost first: a call written inside another's argument travels with it.
        places.sort_by_key(|(_, place)| place.range.len());
        out.calls = places.len();
        let mut writer = Writer::new(self, view, places.first().map(|(at, _)| at.start()));
        for (at, place) in &places {
            writer
                .place(place)
                .map_err(|why| ChangeRefused::here(view, *at, why))?;
        }
        out.after_reads = writer.after_reads;
        let (edits, imported) = writer.into_edits();
        out.edits.extend(edits);
        out.edits.extend(
            ImportEdit::joined(imported)
                .into_iter()
                .map(|import| TextEdit::insert(import.at, import.text)),
        );
        if is_home {
            out.edits
                .push(TextEdit::replace(self.method.declaration, ""));
        }
        Ok(Some(out))
    }
}

/// The line `at` is the whole of, but for the `use function` before it and the `;` after.
fn whole_line(text: &str, at: TextRange) -> Option<TextRange> {
    let start = text[..usize::from(at.start())]
        .rfind('\n')
        .map_or(0, |found| found + 1);
    let end = usize::from(at.end());
    let end = text[end..]
        .find('\n')
        .map_or(text.len(), |found| end + found + 1);
    let line = text[start..end].trim();
    let is_one = line.starts_with("use function")
        && line.ends_with(';')
        && !line.contains([',', '{'])
        && line.matches(';').count() == 1;
    is_one.then_some(TextRange::new(
        TextSize::try_from(start).ok()?,
        TextSize::try_from(end).ok()?,
    ))
}
