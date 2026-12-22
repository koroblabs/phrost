//! The fixes on offer at a place in the file.
//!
//! A pulled request: the client asks about a selection and gets a menu. Nothing here decides what is
//! on it -- see `phrost_analysis::actions` -- and the menu does not wait for the index: a name in
//! the open buffer is a name whether or not the project has finished loading, and a menu that is
//! empty during bootstrap teaches a person the feature does not work. What each offer needs of the
//! project it says itself, and one that needs it is left out until then.

use lspkit_runtime::protocol::{jsonrpc::Result, ls_types::*};
use phrost_analysis::{
    ActionKind, ActionRequest, Deliberate, NewFile, OtherFile, OtherFiles, code_actions,
};
use phrost_syntax_features::allow::{Allowances, MarkerLine, UNUSED, WITHOUT_REASON};
use std::sync::atomic::Ordering;

use super::positions::Positions;
use crate::{convert, server::Backend};

impl Backend {
    pub(crate) async fn answer_code_actions(
        &self,
        params: CodeActionParams,
    ) -> Result<Option<CodeActionResponse>> {
        let Some((_, file)) = self.file_of(&params.text_document.uri).await else {
            return Ok(None);
        };

        let workspace = self.workspace.read().await;
        let Some((text, lines)) = workspace.editable_text(file) else {
            return Ok(None);
        };
        let selection = phrost_model::TextRange::new(
            convert::offset_of(&text, &lines, params.range.start),
            convert::offset_of(&text, &lines, params.range.end),
        );

        let view = workspace.view(file);
        let only = requested_kinds(params.context.only.as_deref());
        // Another file's text, for an offer whose edit lands there: the editor's buffer where the
        // file is open, the disk where it is not -- the same text its ranges are converted with.
        let positions = std::cell::RefCell::new(Positions::over(&workspace));
        let read = |other: &OtherFile| match other {
            OtherFile::Indexed(file) => workspace.text_for_positions(*file).map(|(text, _)| text),
            OtherFile::Configuration(path) => positions.borrow_mut().text_of_path(path),
        };
        // Read at most once and only when a whole-file fix asks: this runs on every cursor rest.
        let marked = std::cell::OnceCell::new();
        let deliberate = |code: &str, at| {
            marked
                .get_or_init(|| Allowances::read(&text))
                .covers(code, at)
        };
        let request = ActionRequest {
            view: &view,
            at: selection,
            only: &only,
            asked: workspace.asked_for(),
            other_files: Some(OtherFiles(&read)),
            deliberate: Some(Deliberate(&deliberate)),
        };
        let uri = params.text_document.uri;
        let creates_files = self.supports_file_creation.load(Ordering::Relaxed);
        let mut offered = code_actions(&request)
            .into_iter()
            .filter(|action| creates_files || action.creates.is_none())
            .filter_map(|action| {
                let edits: Vec<TextEdit> = action
                    .edits
                    .into_iter()
                    .map(|edit| TextEdit {
                        range: convert::range_of(&text, &lines, edit.range),
                        new_text: edit.text,
                    })
                    .collect();
                let mut changes = std::collections::HashMap::new();
                if !edits.is_empty() {
                    changes.insert(uri.clone(), edits);
                }
                // Each other file converted against its own text. One that cannot be read or named
                // drops the whole action: half an edit is a change nobody asked for.
                for elsewhere in action.elsewhere {
                    let path = match &elsewhere.file {
                        OtherFile::Indexed(file) => workspace.path_of(*file),
                        OtherFile::Configuration(path) => path,
                    };
                    let other_uri = Uri::from_file_path(path)?;
                    let mut positions = positions.borrow_mut();
                    let converted = elsewhere
                        .edits
                        .into_iter()
                        .map(|edit| {
                            let range = match &elsewhere.file {
                                OtherFile::Indexed(file) => positions.range(*file, edit.range),
                                OtherFile::Configuration(path) => {
                                    positions.locate_path(path, edit.range).map(|at| at.range)
                                }
                            };
                            Some(TextEdit {
                                range: range?,
                                new_text: edit.text,
                            })
                        })
                        .collect::<Option<_>>()?;
                    changes.insert(other_uri, converted);
                }
                let edit = match action.creates {
                    Some(created) => creating(created, changes)?,
                    None => WorkspaceEdit {
                        changes: Some(changes),
                        ..WorkspaceEdit::default()
                    },
                };
                Some(CodeActionOrCommand::CodeAction(CodeAction {
                    title: action.title,
                    kind: Some(lsp_kind(action.kind)),
                    // Still not attached to the diagnostics the client sent. What is on offer is
                    // derived from the index, so an offer stands whether or not the client's list is
                    // current -- and a client that sent none still gets the menu. The code the
                    // action repairs travels on the action itself instead.
                    diagnostics: None,
                    edit: Some(edit),
                    is_preferred: Some(action.preferred),
                    ..CodeAction::default()
                }))
            })
            .collect::<Vec<_>>();
        if only.is_empty() || only.contains(&ActionKind::Refactor) {
            offered.extend(self.signature_changes_at(&workspace, file, &view, selection, &uri));
            offered.extend(self.method_inlining_at(&workspace, file, &view, selection, &uri));
        }
        if only.is_empty() || only.contains(&ActionKind::QuickFix) {
            offered.extend(self.undeclared_arguments_at(&workspace, &view, selection));
        }
        // Last, so that repairing a finding is read before excusing it. Not over a template, whose
        // text is markup and holds no such comment.
        if (only.is_empty() || only.contains(&ActionKind::QuickFix))
            && !workspace.is_template(workspace.path_of(file))
        {
            offered.extend(marking_as_deliberate(
                &uri,
                &text,
                &lines,
                &params.context.diagnostics,
            ));
        }

        Ok(Some(offered))
    }
}

/// The one edit that creates a file, fills it and changes what else the action changes.
///
/// `changes` cannot name an operation on a file, so everything goes through `documentChanges`, in
/// the order it has to happen in. Refused by the client if the file is there after all.
fn creating(
    created: NewFile,
    changes: std::collections::HashMap<Uri, Vec<TextEdit>>,
) -> Option<WorkspaceEdit> {
    let uri = Uri::from_file_path(&created.path)?;
    let edited = |uri: Uri, edits: Vec<TextEdit>| {
        DocumentChangeOperation::Edit(TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier { uri, version: None },
            edits: edits.into_iter().map(OneOf::Left).collect(),
        })
    };
    let mut operations = vec![
        DocumentChangeOperation::Op(ResourceOp::Create(CreateFile {
            uri: uri.clone(),
            options: Some(CreateFileOptions {
                overwrite: Some(false),
                ignore_if_exists: Some(false),
            }),
            annotation_id: None,
        })),
        edited(
            uri,
            vec![TextEdit {
                range: Range::default(),
                new_text: created.text,
            }],
        ),
    ];
    operations.extend(changes.into_iter().map(|(uri, edits)| edited(uri, edits)));
    Some(WorkspaceEdit {
        document_changes: Some(DocumentChanges::Operations(operations)),
        ..WorkspaceEdit::default()
    })
}

/// `Allow doc-missing-throws here`, for each finding the client says is under the cursor.
///
/// From the client's list and not from the checks run again: this is asked on every cursor rest, and
/// what a person is excusing is the squiggle they are looking at. The reason is theirs to write --
/// a marker without one allows nothing and says so, which is what brings them to the line.
fn marking_as_deliberate(
    uri: &Uri,
    text: &str,
    lines: &phrost_model::LineIndex,
    findings: &[Diagnostic],
) -> Vec<CodeActionOrCommand> {
    let mut marked: Vec<&str> = Vec::new();
    findings
        .iter()
        .filter_map(|finding| {
            let ours = matches!(finding.source.as_deref(), Some("phrost" | "phrost lint"));
            let Some(NumberOrString::String(code)) = &finding.code else {
                return None;
            };
            // The marker's own two findings are about the marker, and a file that does not parse
            // has nothing for one to cover.
            if !ours
                || [WITHOUT_REASON, UNUSED, "syntax"].contains(&code.as_str())
                || marked.contains(&code.as_str())
            {
                return None;
            }
            marked.push(code);
            let at = phrost_model::TextRange::new(
                convert::offset_of(text, lines, finding.range.start),
                convert::offset_of(text, lines, finding.range.end),
            );
            let line = MarkerLine::over(text, code, at)?;
            let edit = TextEdit {
                range: convert::range_of(text, lines, phrost_model::TextRange::empty(line.at)),
                new_text: line.text,
            };
            Some(CodeActionOrCommand::CodeAction(CodeAction {
                title: format!("Allow `{code}` here"),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![finding.clone()]),
                edit: Some(WorkspaceEdit {
                    changes: Some(std::collections::HashMap::from([(uri.clone(), vec![edit])])),
                    ..WorkspaceEdit::default()
                }),
                is_preferred: Some(false),
                ..CodeAction::default()
            }))
        })
        .collect()
}

/// The protocol's kind for one of ours.
fn lsp_kind(kind: ActionKind) -> CodeActionKind {
    match kind {
        ActionKind::QuickFix => CodeActionKind::QUICKFIX,
        ActionKind::Refactor => CodeActionKind::REFACTOR,
        ActionKind::OrganizeImports => CodeActionKind::SOURCE_ORGANIZE_IMPORTS,
        ActionKind::FixAll => CodeActionKind::SOURCE_FIX_ALL,
    }
}

/// Which of our kinds a client's filter selects.
///
/// The protocol's kinds are a dotted hierarchy and a filter matches by prefix, so a client asking
/// for `refactor` means every refactor. Translating here rather than in `phrost-analysis` is what
/// keeps protocol types out of that crate. An absent filter means everything, which is not the same
/// as an empty one -- but an empty `only` from a client asking for nothing has nothing to offer
/// either way, so both read as "no restriction" and the menu is filtered by what applies.
fn requested_kinds(only: Option<&[CodeActionKind]>) -> Vec<ActionKind> {
    let Some(only) = only else {
        return Vec::new();
    };
    [
        (ActionKind::QuickFix, CodeActionKind::QUICKFIX),
        (ActionKind::Refactor, CodeActionKind::REFACTOR),
        (
            ActionKind::OrganizeImports,
            CodeActionKind::SOURCE_ORGANIZE_IMPORTS,
        ),
        (ActionKind::FixAll, CodeActionKind::SOURCE_FIX_ALL),
    ]
    .into_iter()
    .filter(|(_, ours)| {
        only.iter()
            .any(|asked| ours.as_str().starts_with(asked.as_str()))
    })
    .map(|(kind, _)| kind)
    .collect()
}
