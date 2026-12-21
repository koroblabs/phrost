//! Putting a `try` around code, with a `catch` for what it throws.
//!
//! What it goes around and what that throws is [`guarded_at`](phrost_view::IndexView::guarded_at).
//!
//! # The handler throws it again
//!
//! An empty `catch` is a program that swallows its failures, and it stays one until somebody
//! remembers to come back. Rethrown, the code does what it did before the edit, and what to do
//! instead is the line under the cursor.

use phrost_view::{Guarded, ImportEdit};

use super::{
    ActionKind, ActionSubject, CodeAction, DocStyle, Offer, SubjectSites, TextEdit,
    names::ClassNames,
};

pub(super) struct SurroundWithTry;

/// Caught where nothing says what the code throws.
const ANYTHING: &str = "Exception";

impl Offer for SurroundWithTry {
    fn kind(&self) -> ActionKind {
        ActionKind::Refactor
    }

    /// What is thrown is read off the declarations of what is called.
    fn needs_the_project(&self) -> bool {
        true
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::Expression
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        let Some(found) = view.guarded_at(sites.at()) else {
            return;
        };
        let mut names = ClassNames::at(view, found.range.start());
        let caught: Vec<String> = match found.throws.is_empty() {
            true => vec![names.written(ANYTHING)],
            false => found
                .throws
                .iter()
                .map(|class| names.written(class.as_str()))
                .collect(),
        };
        let style = DocStyle::named(view.house_style());
        let mut edits: Vec<TextEdit> = ImportEdit::joined(names.into_imports())
            .into_iter()
            .map(|import| TextEdit::insert(import.at, import.text))
            .collect();
        edits.push(TextEdit::replace(
            found.range,
            Self::written(&found, &caught, style),
        ));
        out.push(CodeAction {
            title: "Surround with try/catch".to_owned(),
            edits,
            preferred: false,
            kind: ActionKind::Refactor,
            fixes: None,
            elsewhere: Vec::new(),
            creates: None,
        });
    }
}

impl SurroundWithTry {
    fn written(found: &Guarded, caught: &[String], style: DocStyle) -> String {
        let Guarded {
            code,
            indent,
            step,
            variable,
            ..
        } = found;
        let between = match style {
            DocStyle::Drupal => format!("}}\n{indent}catch"),
            DocStyle::Plain => "} catch".to_owned(),
        };
        format!(
            "try {{\n{indent}{step}{code}\n{indent}{between} ({} ${variable}) \
             {{\n{indent}{step}throw ${variable};\n{indent}}}",
            caught.join(" | ")
        )
    }
}
