//! The `use` lines a change takes, and the ones it leaves nothing for.
//!
//! Code that goes takes the last use of an import with it, and an import only that code needed is a
//! finding the change made. What was unused before is left as it was: it is not this change's.

use phrost_model::{TextRange, TextSize};
use phrost_view::{ImportEdit, IndexView};

use crate::{TextEdit, actions::unused_import::removal_edit};

/// Adds the lines for `imported` to `edits`, and takes out those only the replaced code used.
///
/// `edits` are all of the file's others, none of them inside another.
pub(crate) fn settle_imports(
    view: &IndexView<'_>,
    imported: impl IntoIterator<Item = ImportEdit>,
    edits: &mut Vec<TextEdit>,
) {
    let mut runs = lines_left_unused(view, edits);
    for import in ImportEdit::joined(imported) {
        let at = TextRange::empty(import.at);
        // Beside a line that goes, the two are one edit: a client may refuse edits that touch.
        match runs.iter_mut().find(|run| run.range.contains_range(at)) {
            Some(run) => {
                run.text.push_str(import.text.trim_matches('\n'));
                run.text.push('\n');
            }
            None => edits.push(TextEdit::insert(import.at, import.text)),
        }
    }
    let text = view.current_text().unwrap_or_default();
    for run in &mut runs {
        let (start, end) = (usize::from(run.range.start()), usize::from(run.range.end()));
        // The whole block went, and the blank lines around it are one too many.
        if run.text.is_empty() && text[..start].ends_with("\n\n") && text[end..].starts_with('\n') {
            run.range = TextRange::new(run.range.start(), run.range.end() + TextSize::from(1));
        }
    }
    edits.append(&mut runs);
}

/// The lines to take out, those that follow one another as one edit.
fn lines_left_unused(view: &IndexView<'_>, edits: &[TextEdit]) -> Vec<TextEdit> {
    let gone: Vec<TextRange> = edits
        .iter()
        .map(|edit| edit.range)
        .filter(|range| !range.is_empty())
        .collect();
    let mut runs: Vec<TextEdit> = Vec::new();
    // In the order they are written.
    for import in view.imports_used_only_in(&gone) {
        // The new text may use it still, and a word that only looks like it keeps the line.
        if edits
            .iter()
            .any(|edit| writes(&edit.text, import.local.as_str()))
        {
            continue;
        }
        let Some(line) = removal_edit(view, &import) else {
            continue;
        };
        if gone.iter().any(|one| {
            one.intersect(line.range)
                .is_some_and(|both| !both.is_empty())
        }) {
            continue;
        }
        match runs.last_mut() {
            Some(run) if run.range.end() == line.range.start() => {
                run.range = run.range.cover(line.range);
            }
            _ => runs.push(line),
        }
    }
    runs
}

/// Whether `text` has `name` where a class, a function or a constant could be: `$order` and
/// `->order` are neither, whatever `Order` is.
fn writes(text: &str, name: &str) -> bool {
    let mut before = "";
    text.split_inclusive(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .any(|part| {
            let word = part.trim_end_matches(|ch: char| !ch.is_alphanumeric() && ch != '_');
            let is_other = before.ends_with(['$', '>']);
            before = part;
            !is_other && word.eq_ignore_ascii_case(name)
        })
}
