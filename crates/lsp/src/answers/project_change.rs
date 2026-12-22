//! A change to the whole project from the menu -- a signature with everything that calls it, a
//! method inlined -- worked out once it is chosen.
//!
//! The menu carries what was asked for and no edit: the edit is a pass over the project, and a menu
//! is computed at every rest of the cursor. `codeAction/resolve` brings the item back when a person
//! picks it. Refused with a sentence, as a rename is -- see `phrost_analysis::ProjectPlan`.

use std::{collections::HashMap, sync::atomic::Ordering};

use lspkit_runtime::protocol::{
    jsonrpc::{Error, ErrorCode, Result},
    ls_types::*,
};
use phrost_analysis::{
    AddedParameter, ChangePlan, ChangeRefused, FileEdits, InlinePlan, MethodInlining, OtherFile,
    OtherFiles, ParameterEdit, ProjectPlan, SignatureChange,
};
use phrost_model::{FileId, TextRange};
use phrost_view::{IndexView, undeclared_argument::WrittenPart};
use serde_json::{Value, json};

use super::{positions::Positions, sweep_project};
use crate::{server::Backend, workspace::Workspace};

/// What an item of the menu says of the change it stands for, and reads back when it is chosen.
struct Asked {
    /// The file declaring it, which need not be the one the menu was asked for in.
    uri: Uri,
    change: AskedChange,
}

enum AskedChange {
    Signature(SignatureChange),
    Inlining(MethodInlining),
}

impl Asked {
    const REMOVE: &str = "remove";
    const MOVE_RIGHT: &str = "moveRight";
    const ADD: &str = "add";
    const INLINE: &str = "inline";

    fn inlining(uri: &Uri, asked: &MethodInlining) -> Value {
        json!({
            "uri": uri,
            "container": asked.container,
            "callable": asked.callable,
            "edit": Self::INLINE,
        })
    }

    fn written(uri: &Uri, change: &SignatureChange) -> Value {
        json!({
            "uri": uri,
            "container": change.container,
            "callable": change.callable,
            "at": change.at,
            "parameter": change.parameter,
            "edit": match &change.edit {
                ParameterEdit::Remove => Self::REMOVE,
                ParameterEdit::MoveRight => Self::MOVE_RIGHT,
                ParameterEdit::Add(_) => Self::ADD,
            },
            "added": match &change.edit {
                ParameterEdit::Add(added) => json!({
                    "hint": added.hint.as_ref().map(Self::part),
                    "nullable": added.nullable,
                    "value": added.value.as_ref().map(|value| {
                        value.iter().map(Self::part).collect::<Vec<_>>()
                    }),
                    "passed": added.is_passed,
                }),
                _ => Value::Null,
            },
        })
    }

    fn part(part: &WrittenPart) -> Value {
        match part {
            WrittenPart::Text(text) => json!({ "text": text }),
            WrittenPart::Class(class) => json!({ "class": class }),
        }
    }

    fn read_part(part: &Value) -> Option<WrittenPart> {
        match (part["text"].as_str(), part["class"].as_str()) {
            (Some(text), _) => Some(WrittenPart::Text(text.into())),
            (None, Some(class)) => Some(WrittenPart::Class(class.into())),
            (None, None) => None,
        }
    }

    fn read_added(added: &Value) -> Option<AddedParameter> {
        Some(AddedParameter {
            hint: Self::read_part(&added["hint"]),
            nullable: added["nullable"].as_bool()?,
            value: match added["value"].as_array() {
                Some(parts) => Some(parts.iter().map(Self::read_part).collect::<Option<_>>()?),
                None => None,
            },
            is_passed: added["passed"].as_bool()?,
        })
    }

    fn read(data: &Value) -> Option<Self> {
        Some(Self {
            uri: data["uri"].as_str()?.parse().ok()?,
            change: Self::read_change(data)?,
        })
    }

    fn read_change(data: &Value) -> Option<AskedChange> {
        let text = |key: &str| data[key].as_str().map(Box::from);
        let (container, callable) = (text("container"), text("callable")?);
        let edit = match data["edit"].as_str()? {
            Self::INLINE => {
                return Some(AskedChange::Inlining(MethodInlining {
                    container,
                    callable,
                }));
            }
            Self::REMOVE => ParameterEdit::Remove,
            Self::MOVE_RIGHT => ParameterEdit::MoveRight,
            Self::ADD => ParameterEdit::Add(Self::read_added(&data["added"])?),
            _ => return None,
        };
        Some(AskedChange::Signature(SignatureChange {
            container,
            callable,
            at: usize::try_from(data["at"].as_u64()?).ok()?,
            parameter: text("parameter")?,
            edit,
        }))
    }
}

impl Backend {
    /// The changes on offer to the signature `at` is in, for a client that will ask for the edit.
    pub(super) fn signature_changes_at(
        &self,
        workspace: &Workspace,
        file: FileId,
        view: &IndexView<'_>,
        at: TextRange,
        uri: &Uri,
    ) -> Vec<CodeActionOrCommand> {
        if !self.offers_late_edits()
            || !workspace.is_own_code(file)
            || workspace.is_template(workspace.path_of(file))
        {
            return Vec::new();
        }
        phrost_analysis::signature_changes(view, at, &|file| workspace.is_own_code(file))
            .into_iter()
            .map(|(title, change)| {
                Self::item(
                    title,
                    CodeActionKind::REFACTOR,
                    Asked::written(uri, &change),
                )
            })
            .collect()
    }

    /// The method named at `at` inlined, for a client that will ask for the edit.
    pub(super) fn method_inlining_at(
        &self,
        workspace: &Workspace,
        file: FileId,
        view: &IndexView<'_>,
        at: TextRange,
        uri: &Uri,
    ) -> Option<CodeActionOrCommand> {
        if !self.offers_late_edits() || !workspace.is_own_code(file) {
            return None;
        }
        let (title, asked) =
            phrost_analysis::method_inlining(view, at, &|file| workspace.is_own_code(file))?;
        let data = Asked::inlining(uri, &asked);
        Some(Self::item(title, CodeActionKind::REFACTOR_INLINE, data))
    }

    /// The parameters on offer for an argument the call at `at` passes and its callee does not take.
    pub(super) fn undeclared_arguments_at(
        &self,
        workspace: &Workspace,
        view: &IndexView<'_>,
        at: TextRange,
    ) -> Vec<CodeActionOrCommand> {
        if !self.offers_late_edits() {
            return Vec::new();
        }
        phrost_analysis::undeclared_arguments(view, at, &|file| workspace.is_own_code(file))
            .into_iter()
            .filter_map(|(title, declared_in, change)| {
                let uri = Uri::from_file_path(workspace.path_of(declared_in))?;
                let data = Asked::written(&uri, &change);
                Some(Self::item(title, CodeActionKind::QUICKFIX, data))
            })
            .collect()
    }

    /// Whether the project is there to be changed, and the client asks for an edit it is not given.
    fn offers_late_edits(&self) -> bool {
        self.indexed.load(Ordering::Relaxed) && self.supports_late_edits.load(Ordering::Relaxed)
    }

    fn item(title: String, kind: CodeActionKind, data: Value) -> CodeActionOrCommand {
        CodeActionOrCommand::CodeAction(CodeAction {
            title,
            kind: Some(kind),
            is_preferred: Some(false),
            data: Some(data),
            ..CodeAction::default()
        })
    }

    /// The item again, with its edit. One that came with an edit is returned as it is.
    pub(crate) async fn answer_resolved_action(
        &self,
        mut action: CodeAction,
    ) -> Result<CodeAction> {
        let asked = action.data.as_ref().and_then(Asked::read);
        let (Some(asked), None) = (asked, &action.edit) else {
            return Ok(action);
        };
        self.require_ready().await?;
        let Some((_, file)) = self.file_of(&asked.uri).await else {
            return Err(refused("This file is no longer in the project."));
        };

        let (changes, notes) = match asked.change {
            AskedChange::Signature(change) => {
                self.carried_out(file, |view, is_own| ChangePlan::new(view, change, is_own))
                    .await?
            }
            AskedChange::Inlining(asked) => {
                self.carried_out(file, |view, is_own| InlinePlan::new(view, asked, is_own))
                    .await?
            }
        };
        if !notes.is_empty() {
            self.client
                .show_message(MessageType::INFO, notes.join(" "))
                .await;
        }
        action.edit = Some(WorkspaceEdit {
            changes: Some(changes),
            ..WorkspaceEdit::default()
        });
        Ok(action)
    }

    /// A plan made from the declaring file and asked of every file it may reach.
    async fn carried_out<P>(
        &self,
        file: FileId,
        planned: impl FnOnce(
            &IndexView<'_>,
            &dyn Fn(FileId) -> bool,
        ) -> std::result::Result<P, ChangeRefused>,
    ) -> Result<(HashMap<Uri, Vec<TextEdit>>, Vec<String>)>
    where
        P: ProjectPlan + Sync,
        P::Answer: Send,
    {
        let plan = {
            let workspace = self.workspace.read().await;
            workspace
                .analysed(file, |view| {
                    planned(view, &|file| workspace.is_own_code(file))
                })
                .ok_or_else(|| refused("The file declaring this cannot be read."))?
                .map_err(|why| explained(&workspace, why))?
        };
        let answers = sweep_project(&self.workspace, plan.query(), |workspace, path| {
            changed_in(workspace, path, &plan).into_iter().collect()
        })
        .await;
        let workspace = self.workspace.read().await;
        put_together(&workspace, &plan, answers).map_err(|why| explained(&workspace, why))
    }
}

/// Every file's answer as one edit, with what is left to tell the person.
#[allow(clippy::type_complexity)]
fn put_together<P: ProjectPlan>(
    workspace: &Workspace,
    plan: &P,
    answers: Vec<Changed<P>>,
) -> std::result::Result<(HashMap<Uri, Vec<TextEdit>>, Vec<String>), ChangeRefused> {
    let mut answers = answers
        .into_iter()
        .collect::<std::result::Result<Vec<P::Answer>, _>>()?;
    for &above in plan.above() {
        let said = workspace.analysed(above, |view| plan.in_file_above(view));
        answers.extend(said.transpose()?.flatten());
    }

    let positions = std::cell::RefCell::new(Positions::over(workspace));
    let read = |other: &OtherFile| match other {
        OtherFile::Indexed(file) => workspace.text_for_positions(*file).map(|(text, _)| text),
        OtherFile::Configuration(path) => positions.borrow_mut().text_of_path(path),
    };
    let change = plan.finish(answers, OtherFiles(&read))?;

    let mut positions = positions.borrow_mut();
    let mut changes: HashMap<Uri, Vec<TextEdit>> = HashMap::new();
    for FileEdits { file, edits } in change.files {
        // Half of a change is worse than none, so one file out of reach stops it all.
        let lost = |range| ChangeRefused {
            why: "A file that has to change cannot be read.".to_owned(),
            at: Some((file.clone(), range)),
        };
        let path = match &file {
            OtherFile::Indexed(file) => workspace.path_of(*file),
            OtherFile::Configuration(path) => path,
        };
        for edit in edits {
            let uri = Uri::from_file_path(path).ok_or_else(|| lost(edit.range))?;
            let range = match &file {
                OtherFile::Indexed(file) => positions.range(*file, edit.range),
                OtherFile::Configuration(path) => {
                    positions.locate_path(path, edit.range).map(|at| at.range)
                }
            };
            changes.entry(uri).or_default().push(TextEdit {
                range: range.ok_or_else(|| lost(edit.range))?,
                new_text: edit.text,
            });
        }
    }
    Ok((changes, change.notes))
}

/// One file's part of the change, or what in it stands in the way.
type Changed<P> = std::result::Result<<P as ProjectPlan>::Answer, ChangeRefused>;

/// One candidate's answer. Nothing for a file that cannot be read any more.
fn changed_in<P: ProjectPlan>(
    workspace: &Workspace,
    path: &std::path::Path,
    plan: &P,
) -> Option<Changed<P>> {
    let file = workspace.file_id(path)?;
    let answer = workspace.analysed(file, |view| plan.in_file(view))?;
    match answer {
        // Code the project reads and does not own, wherever its framework keeps it.
        Ok(Some(change)) if !P::edits(&change).is_empty() && !workspace.is_own_code(file) => {
            Some(Err(ChangeRefused {
                why: "This call is not in this project's own code.".to_owned(),
                at: P::edits(&change)
                    .first()
                    .map(|edit| (OtherFile::Indexed(file), edit.range)),
            }))
        }
        Ok(change) => change.map(Ok),
        Err(why) => Some(Err(why)),
    }
}

/// The refusal with the place it is about, which a message has no other way to point at.
fn explained(workspace: &Workspace, refusal: ChangeRefused) -> Error {
    let place = refusal.at.and_then(|(file, range)| {
        let mut positions = Positions::over(workspace);
        let (path, line) = match &file {
            OtherFile::Indexed(file) => (
                workspace.path_of(*file),
                positions.range(*file, range)?.start.line,
            ),
            OtherFile::Configuration(path) => (
                &**path,
                positions.locate_path(path, range)?.range.start.line,
            ),
        };
        let name = path.file_name()?.to_string_lossy();
        Some(format!("{name}:{}", line + 1))
    });
    refused(&match place {
        Some(place) => format!("{place}: {}", refusal.why),
        None => refusal.why,
    })
}

fn refused(why: &str) -> Error {
    Error {
        code: ErrorCode::InvalidRequest,
        message: why.to_owned().into(),
        data: None,
    }
}
