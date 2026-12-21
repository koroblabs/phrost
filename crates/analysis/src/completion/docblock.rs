//! The whole docblock, offered the moment `/**` is typed above a declaration that has none.
//!
//! Only for the closed form, `/** */`, which an editor writes by itself. An unclosed `/**` takes
//! the code below into the comment, so the declaration is neither in the tree nor in the index, and
//! there is nothing to describe.

use phrost_model::{SymbolKind, TextRange, TextSize};
use phrost_view::IndexView;

use super::{CompletionItem, CompletionList, Insertion};
use crate::actions::docblock_for;

/// The one item for a docblock at `offset`, or `None` anywhere else.
///
/// Apart from [`completions`](super::completions) because a `*` triggers a request wherever it is
/// typed, and that request may be answered with this and nothing else.
pub fn docblock_completion(view: &IndexView<'_>, offset: TextSize) -> Option<CompletionList> {
    let text = view.current_text()?;
    let comment = empty_docblock_around(text, usize::from(offset))?;
    let found = view.documentable_below(comment)?;

    let indent = view.indentation_at(comment.start());
    let found = phrost_view::Documentable { indent, ..found };
    let (block, summary_end) = docblock_for(view, &found);
    // The `/**` stays, so what is replaced holds no character a client filters by.
    let opening = "/**".len();
    let replace = TextRange::new(
        comment.start() + TextSize::try_from(opening).ok()?,
        comment.end(),
    );

    Some(CompletionList {
        items: vec![CompletionItem {
            demoted: false,
            deprecated: false,
            label: "/** … */".to_owned(),
            kind: SymbolKind::Keyword,
            detail: Some(format!("Document {}()", found.name)),
            describe: None,
            insert: Some(Insertion {
                text: block[opening..].to_owned(),
                cursor: Some(summary_end - opening),
                also_removes: None,
            }),
            call: None,
            import: None,
        }],
        replace,
        is_complete: false,
    })
}

/// The `/** */` alone on its line with the cursor inside it, when nothing above it already
/// documents what follows.
fn empty_docblock_around(text: &str, at: usize) -> Option<TextRange> {
    let start = text.get(..at)?.rfind('\n').map_or(0, |found| found + 1);
    let end = text[at..].find('\n').map_or(text.len(), |found| at + found);
    let before = text[start..at].trim_start();
    if !before.strip_prefix("/**")?.trim().is_empty() {
        return None;
    }
    let after = text[at..end].trim_start();
    if !after.strip_prefix("*/")?.trim().is_empty() {
        return None;
    }

    let opens = at - before.len();
    let closes = end - after.len() + "*/".len();
    // A docblock right above belongs to the same declaration -- except a file's own.
    let above = text[..opens].trim_end();
    if above.ends_with("*/")
        && let Some(previous) = above.rfind("/*").map(|found| &above[found..])
        && previous.starts_with("/**")
        && !previous.contains("@file")
    {
        return None;
    }
    Some(TextRange::new(
        TextSize::try_from(opens).ok()?,
        TextSize::try_from(closes).ok()?,
    ))
}
