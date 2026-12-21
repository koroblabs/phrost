//! Moving a file or a directory of them, and taking the classes they declare along.
//!
//! PSR-4 makes a class's fully-qualified name a function of where its file is: the directory
//! decides the namespace and the basename decides the class. So renaming the file is a rename of
//! the class, and an editor that moves the file without saying so leaves a project that no longer
//! autoloads -- which is not a diagnostic anybody sees until something fails at runtime.
//!
//! Answered before the move rather than after (`willRenameFiles`), because the edits and the move
//! then land in one undo step and the client applies them to the file it is about to move.
//!
//! The half that is not a rewrite: a class reached by *sharing a namespace* is written bare and
//! imported nowhere, so a move breaks it and there is no line to change -- one has to be written.
//! Both directions of that, because a file has one name of its own and as many neighbours as it
//! uses: the files that reached the moved class this way, and the moved file's own reach into the
//! namespace it is leaving. Measured on a three-file project: without the two lines this writes,
//! the move it had just offered produced **four** `undefined-type` errors.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use lspkit_runtime::protocol::{jsonrpc::Result, ls_types::*};
use phrost_model::{FileId, TextSize};

use crate::{answers::positions::Positions, server::Backend};

impl Backend {
    pub(crate) async fn answer_will_rename(
        &self,
        params: RenameFilesParams,
    ) -> Result<Option<WorkspaceEdit>> {
        // Not `require_ready`: a client sends this as part of a drag, and refusing with an error
        // would put a dialogue in front of somebody who moved a file while the project was still
        // being read. Nothing to say is the right answer then.
        if !self.workspace.read().await.is_ready() {
            return Ok(None);
        }

        let mut edits: HashMap<Uri, Vec<TextEdit>> = HashMap::new();
        let moves = self.moves_of(&params.files).await;
        let mut wanted = Vec::new();
        for one in &moves.files {
            wanted.extend(self.plan_rename(one, &moves, &mut edits).await);
        }
        {
            // Together and last: two moved classes imported into one file land at one offset, and
            // two edits at one place are the client's to order.
            let workspace = self.workspace.read().await;
            let mut positions = Positions::over(&workspace);
            add_imports(&workspace, &mut positions, wanted, &mut edits);
        }
        if edits.is_empty() {
            return Ok(None);
        }
        Ok(Some(WorkspaceEdit {
            changes: Some(super::rename::one_edit_per_place(edits)),
            document_changes: None,
            change_annotations: None,
        }))
    }

    /// Every file that moves and whose path says what it declares, with both of its names.
    ///
    /// A directory is every file below it: a client renaming one sends the directory and nothing
    /// else, so each file's new path is worked out here.
    ///
    /// Silent about every reason to leave a file out, and there are many honest ones: a file outside
    /// every source root, one the project does not own, one whose move changes neither half of the
    /// name. A rename that cannot be derived is not an error to report.
    async fn moves_of(&self, renamed: &[FileRename]) -> Moves {
        let workspace = self.workspace.read().await;
        let mut moves = Moves::default();
        for rename in renamed {
            let (Some(old), Some(new)) = (path_of(&rename.old_uri), path_of(&rename.new_uri))
            else {
                continue;
            };
            if workspace.file_id(&old).is_some() {
                moves.files.extend(Move::of(&workspace, &old, &new));
                continue;
            }
            for file in workspace.own_files_under(&old) {
                if let Ok(below) = file.strip_prefix(&old) {
                    moves
                        .files
                        .extend(Move::of(&workspace, &file, &new.join(below)));
                }
            }
        }
        for one in &moves.files {
            let declared = workspace.analysed(one.file, |view| {
                view.declared_classes()
                    .into_iter()
                    .map(|declared| declared.fqn.as_str().to_owned())
                    .collect::<Vec<_>>()
            });
            for fqn in declared.unwrap_or_default() {
                moves.classes.insert(fqn, one.new_namespace.clone());
            }
            moves.namespaces.insert(one.file, one.new_namespace.clone());
        }
        moves
    }

    /// The edits one moved file asks for, appended to what the others asked for, and the `use`
    /// lines it makes necessary.
    ///
    /// Silent as well about a file that declares no class of its own name.
    async fn plan_rename(
        &self,
        one: &Move,
        moves: &Moves,
        edits: &mut HashMap<Uri, Vec<TextEdit>>,
    ) -> Vec<Wanted> {
        let Move {
            file: moved,
            old_name,
            new_name,
            old_namespace,
            new_namespace,
        } = one;
        let moved = *moved;
        let workspace = self.workspace.read().await;

        // The declaration this file is named after, and where the file says which namespace it is
        // in. Both come from the tree: the class is found by name among what the file declares, so
        // a file holding several classes contributes only the one PSR-4 can reach.
        let Some(Some((declaration, namespace))) = workspace.analysed(moved, |view| {
            // Whatever kind it is: an interface, a trait and an enum are found by their path the
            // same way a class is.
            let declaration = view
                .declared_classes()
                .into_iter()
                .find(|declared| {
                    declared
                        .fqn
                        .as_str()
                        .rsplit('\\')
                        .next()
                        .is_some_and(|name| name == old_name)
                })
                .map(|declared| declared.name_range);
            Some((declaration?, view.declared_namespace()))
        }) else {
            return Vec::new();
        };
        let target = workspace.analysed(moved, |view| {
            phrost_analysis::rename_target(view, declaration.start())
                .map(|target| (target.sweep_query(view), target))
        });
        let Some(Some((needles, target))) = target else {
            return Vec::new();
        };
        drop(workspace);

        if needles.is_empty() {
            return Vec::new();
        }
        let found = super::sweep_references(&self.workspace, &target, &needles).await;

        let workspace = self.workspace.read().await;
        let mut positions = Positions::over(&workspace);

        // The file's own `namespace` line, when the move changed which namespace it is in. Skipped
        // for a file with none or with several: `declared_namespace` says why neither is a file a
        // path can name.
        if old_namespace != new_namespace
            && let Some(namespace) = namespace
            && let Some(uri) = positions.uri(moved)
            && let Some(at) = positions.range(moved, namespace.name_range)
        {
            edits.entry(uri).or_default().push(TextEdit {
                range: at,
                new_text: new_namespace.clone(),
            });
        }

        let new_fqn = format!("{new_namespace}\\{new_name}");
        let old_fqn = format!("{old_namespace}\\{old_name}");
        // Where a bare mention of the class is written, per file. Bare is what a namespace change
        // breaks and what an import fixes: it resolved either through a `use` line, which this
        // pass rewrites, or through sharing a namespace with the class, which stops being true.
        let mut bare: HashMap<FileId, TextSize> = HashMap::new();
        for reference in &found {
            if let Some(written) = positions.written(reference.file, reference.range)
                && !written.trim_start_matches('\\').contains('\\')
            {
                bare.entry(reference.file)
                    .or_insert(reference.range.start());
            }
        }

        for reference in found {
            let Some(uri) = positions.uri(reference.file) else {
                continue;
            };
            let Some(written) = positions.written(reference.file, reference.range) else {
                continue;
            };
            // Three cases, and the middle one is why this cannot be one rule. A name written
            // *qualified* while the namespace moves has to be rewritten whole -- `use App\Repo;`
            // names a place that no longer holds the class. A name written qualified while only
            // the basename changes needs its last segment and no more, which is the edit an
            // ordinary rename makes and keeps the diff to the word that changed. And a *bare*
            // name is never rewritten whole whatever moved: it leans on an import or on sharing a
            // namespace, and a qualified name written there would resolve relative to wherever it
            // sits.
            let qualified = written.trim_start_matches('\\').contains('\\');
            let edit = match (qualified, old_namespace != new_namespace) {
                (true, true) => {
                    let leading = match written.starts_with('\\') {
                        true => "\\",
                        false => "",
                    };
                    positions
                        .range(reference.file, reference.range)
                        .map(|at| (at, format!("{leading}{new_fqn}")))
                }
                _ if old_name != new_name => positions
                    .rename_range(reference.file, reference.range)
                    .map(|at| (at, new_name.clone())),
                _ => None,
            };
            if let Some((range, new_text)) = edit {
                edits
                    .entry(uri)
                    .or_default()
                    .push(TextEdit { range, new_text });
            }
        }

        // The same class named outside PHP -- a service's `class:`, a route's controller, the id of
        // an autowired service -- where nothing would report it missing until the container is built.
        for (path, range) in super::config_sites_for(&workspace, &target) {
            let Some(text) = positions
                .written_in(&path, range)
                .and_then(|written| moved_name(written, &old_fqn, &new_fqn))
            else {
                continue;
            };
            if let Some(at) = positions.locate_path(&path, range) {
                edits.entry(at.uri).or_default().push(TextEdit {
                    range: at.range,
                    new_text: text,
                });
            }
        }

        // Everything above rewrites names somebody already wrote. What is left is the ones they
        // did not: a class reached by sharing a namespace is written bare and imported nowhere,
        // and moving one of the two out is what turns a rename into a bug somebody else finds.
        if old_namespace == new_namespace {
            return Vec::new();
        }
        let mut wanted: Vec<Wanted> = bare
            .into_iter()
            .filter(|(file, _)| *file != moved)
            // A file that lands beside the class still shares its namespace.
            .filter(|(file, _)| moves.namespaces.get(file) != Some(new_namespace))
            .map(|(file, at)| Wanted {
                file,
                at,
                write: new_fqn.clone(),
                instead: old_fqn.clone(),
            })
            .collect();
        wanted.extend(orphans_of(&workspace, one, moves));
        wanted
    }
}

/// What one request moves, read before anything is planned: whether a name still resolves after the
/// move depends on where everything else lands.
#[derive(Default)]
struct Moves {
    files: Vec<Move>,
    /// The namespace each moved file ends up in.
    namespaces: HashMap<FileId, String>,
    /// The same for every class a moved file declares, by the name it has now.
    ///
    /// Every one of them, not only the one the file is named after. A PHP file may declare several
    /// -- a test file with its fixtures is the ordinary case -- and all of them move with it, so a
    /// bare name reaching one needs no import. Written against the file's own class alone, this
    /// offered `use Illuminate\Tests\Queue\BaseNotification;` for a class declared 190 lines further
    /// down the same file, and PHP refuses it: `Cannot use ... as BaseNotification because the name
    /// is already in use`. The file stops loading, which is the worst thing a move can do and the one
    /// thing `php -l` sees.
    classes: HashMap<String, String>,
}

/// One file's move, as the change it makes to the class the file is named after.
struct Move {
    file: FileId,
    old_name: String,
    new_name: String,
    old_namespace: String,
    new_namespace: String,
}

impl Move {
    fn of(workspace: &crate::workspace::Workspace, old: &Path, new: &Path) -> Option<Self> {
        let file = workspace.file_id(old)?;
        if !workspace.is_own_code(file) {
            return None;
        }
        // The first is the most specific rule, which is the namespace the file is expected to
        // declare -- see `permitted_namespaces` for why there can be more than one.
        let one = Self {
            file,
            old_name: class_name_of(old)?,
            new_name: class_name_of(new)?,
            old_namespace: workspace.permitted_namespace(old)?,
            new_namespace: workspace.permitted_namespace(new)?,
        };
        (one.old_namespace != one.new_namespace || one.old_name != one.new_name).then_some(one)
    }
}

/// The names the *moved* file reached by sharing a namespace with them.
///
/// The mirror of the case above and the larger one: a file has one name of its own and as many
/// neighbours as it uses, and every one of those written bare stops resolving the moment the file
/// leaves. Read from what the file writes rather than from a sweep, because the question is about
/// this file's names and not about any one class's uses.
fn orphans_of(workspace: &crate::workspace::Workspace, one: &Move, moves: &Moves) -> Vec<Wanted> {
    let old_namespace = &one.old_namespace;
    workspace
        .analysed(one.file, |view| {
            view.name_references()
                .into_iter()
                .filter(|name| !name.path.as_str().contains('\\'))
                .filter_map(|name| {
                    let resolved = name.resolved.as_ref()?.as_str();
                    // Resolved by sharing the namespace, which is the only way a bare name breaks
                    // here. One reached through a `use` line keeps working, because the line moves
                    // with the file; one reached anywhere else never depended on this.
                    let neighbour = format!("{old_namespace}\\{}", name.path.as_str());
                    if resolved != neighbour {
                        return None;
                    }
                    // A neighbour that moves too is this file's neighbour still, or somewhere else
                    // again -- and then the plan for *its* file asks for the import.
                    if moves.classes.contains_key(resolved) {
                        return None;
                    }
                    Some(Wanted {
                        file: one.file,
                        at: name.range.start(),
                        instead: neighbour.clone(),
                        write: neighbour,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One `use` line this pass may have to write.
struct Wanted {
    file: FileId,
    /// Where the bare name is, which is what decides the namespace block to write into.
    at: TextSize,
    /// The name to import.
    write: String,
    /// A second spelling that counts as already imported.
    ///
    /// The file that referenced the moved class usually has `use <old>;` and this pass is
    /// rewriting that line to `<new>` -- so asking only whether it imports the new name answers
    /// no, and the file gets the import twice. The two are one question with two spellings, which
    /// is the shape §8 keeps recording.
    instead: String,
}

/// Adds a `use` line per name that needs one, at most one per name per file.
///
/// Grouped and joined rather than emitted one at a time, because every insertion into a file
/// lands at the same offset -- the end of its last import -- and two text edits sharing a
/// position is a thing the protocol leaves the client to order.
fn add_imports(
    workspace: &crate::workspace::Workspace,
    positions: &mut Positions<'_>,
    wanted: Vec<Wanted>,
    edits: &mut HashMap<Uri, Vec<TextEdit>>,
) {
    let mut by_file: HashMap<FileId, Vec<Wanted>> = HashMap::new();
    for one in wanted {
        by_file.entry(one.file).or_default().push(one);
    }

    for (file, mut names) in by_file {
        names.sort_by(|left, right| (left.at, &left.write).cmp(&(right.at, &right.write)));
        names.dedup_by(|left, right| left.write == right.write);
        let placed = workspace.analysed(file, |view| {
            let imported = |fqn: &str| view.imports_path(fqn, phrost_view::ImportKind::ClassLike);
            names
                .iter()
                .filter(|one| !imported(&one.write) && !imported(&one.instead))
                .filter_map(|one| {
                    view.import_placement(one.at, &one.write, phrost_view::ImportKind::ClassLike)
                })
                .map(|edit| (edit.at, edit.text))
                .collect::<Vec<_>>()
        });
        let (Some(placed), Some(uri)) = (placed, positions.uri(file)) else {
            continue;
        };
        // One edit per insertion point, which for a file that has imports is one for all of them.
        let mut joined: std::collections::BTreeMap<TextSize, String> = Default::default();
        for (at, text) in placed {
            joined.entry(at).or_default().push_str(&text);
        }
        for (at, new_text) in joined {
            if let Some(range) = positions.range(file, phrost_model::TextRange::empty(at)) {
                edits
                    .entry(uri.clone())
                    .or_default()
                    .push(TextEdit { range, new_text });
            }
        }
    }
}

/// `written`, a class name in a configuration file, naming the class's new place -- with the
/// leading separator it had. `None` for text that is not this class's name written out.
fn moved_name(written: &str, old_fqn: &str, new_fqn: &str) -> Option<String> {
    let name = written.trim_start_matches('\\');
    let leading = &written[..written.len() - name.len()];
    name.eq_ignore_ascii_case(old_fqn)
        .then(|| format!("{leading}{new_fqn}"))
}

/// The class a PSR-4 file is named after: its basename, when it is PHP.
fn class_name_of(path: &Path) -> Option<String> {
    match path.extension()?.to_str()? {
        "php" => Some(path.file_stem()?.to_str()?.to_owned()),
        _ => None,
    }
}

/// The path of a URI the client sent as a string, which is how the file-operation requests carry
/// them.
fn path_of(uri: &str) -> Option<PathBuf> {
    let uri: Uri = uri.parse().ok()?;
    Some(uri.to_file_path()?.to_path_buf())
}
