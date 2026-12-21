//! Reading the workspace: a file's id, path, version and text, a view for a request, the memory it
//! holds, reference candidates, and whose code a file is.

use super::*;

impl Workspace {
    pub fn file_id(&self, path: &Path) -> Option<FileId> {
        self.vfs.file_id(path)
    }

    pub fn path_of(&self, file: FileId) -> &Path {
        self.vfs.path(file)
    }

    /// The revision this server holds for an open buffer.
    ///
    /// For a task that went to sleep and has to ask whether it is still the latest. `None` for a
    /// file that is not open, which answers the same question the same way.
    pub fn document_version(&self, file: FileId) -> Option<DocumentVersion> {
        Some(self.vfs.open_document(file)?.version())
    }

    /// The version of whatever buffer is open at this path, PHP or configuration.
    ///
    /// By path rather than by `FileId`, because a configuration buffer has none: asked through the
    /// file table, a `services.yml` read as never open, so a quiet edit to one was never published.
    pub fn version_at(&self, path: &Path) -> Option<DocumentVersion> {
        match self.configs.get(path) {
            Some(held) => Some(held.version),
            None => self.document_version(self.vfs.file_id(path)?),
        }
    }

    /// The text of an open buffer, and its line map, for converting positions.
    pub fn document_text(&self, file: FileId) -> Option<(Arc<str>, LineIndex)> {
        let document = self.vfs.open_document(file)?;
        Some((
            document.source().shared_text(),
            LineIndex::new(document.source().text()),
        ))
    }

    /// An open template as the editor holds it, rather than as the PHP the index reads.
    pub fn written_template(&self, file: FileId) -> Option<Arc<str>> {
        self.written_templates.get(self.vfs.path(file)).cloned()
    }

    /// The text of an open buffer, for a request that rewrites it or draws on it: formatting, a
    /// code action, tokens and folds.
    ///
    /// Nothing for a template. What is held for one is the PHP its dialect made -- markup blanked,
    /// comments drawn around text, keywords written over directives -- which answers every question
    /// about an expression and is not what the person wrote: formatted, it would be rewritten
    /// into a PHP file, an import would land in the markup, and its tokens would paint a sentence
    /// as a comment.
    pub fn editable_text(&self, file: FileId) -> Option<(Arc<str>, LineIndex)> {
        if self.is_template(self.vfs.path(file)) {
            return None;
        }
        self.document_text(file)
    }

    /// The text of any indexed file, read from disk if it is not open.
    ///
    /// Used to turn a target range into a client position, and to hand a code action the text of
    /// the other file its edit lands in. A single read of one file is not the request-time scanning
    /// the design rules out, and the alternative — keeping every indexed file's text resident — is
    /// exactly the weight being avoided.
    pub fn text_for_positions(&self, file: FileId) -> Option<(Arc<str>, LineIndex)> {
        if let Some(text) = self.document_text(file) {
            return Some(text);
        }
        let source = SourceText::read(self.vfs.path(file)).ok()?;
        Some((source.shared_text(), LineIndex::new(source.text())))
    }

    /// Where the index's heap went, by part.
    pub fn memory(&self) -> phrost_index::SkeletonMemory {
        self.skeleton.memory()
    }

    /// How many distinct names the index holds, and how much they cost.
    ///
    /// For the `index` command's shape report, which exists so that "names are interned, not
    /// duplicated" is a number somebody can look at rather than a claim in a document.
    pub fn interner_stats(&self) -> phrost_model::InternerStats {
        self.skeleton.interner().stats()
    }

    /// Distinct types across the whole project, which the same report watches for the same reason.
    pub fn type_count(&self) -> usize {
        self.skeleton.types().len()
    }

    /// How many keys each catalog holds, configuration and declarations together.
    ///
    /// In the shape report because a catalog is the one table here that a *framework* fills, so a
    /// wrong provider shows up as a zero rather than as a wrong answer somewhere else.
    pub fn catalog_sizes(&self) -> Vec<(&str, usize)> {
        self.skeleton.returns().catalog_sizes()
    }

    /// Bytes held by the buffers the editor has open.
    ///
    /// Its own figure rather than a row of the skeleton's breakdown, because it is the one number
    /// that is *supposed* to grow: the whole design is declarations for every file and text for the
    /// few being read.
    pub fn open_bytes(&self) -> usize {
        self.vfs
            .files()
            .filter_map(|file| self.vfs.open_document(file))
            .map(|document| document.source().text().len())
            .sum()
    }

    /// A view for a request about one file.
    pub fn view(&self, file: FileId) -> IndexView<'_> {
        IndexView::in_file(&self.skeleton, &self.open, file)
    }

    /// Every buffer the editor has open, with the revision this server holds.
    ///
    /// For re-checking them once the project is ready: a file opened while indexing was still
    /// running has no diagnostics, and nothing else would ever go back and produce them.
    pub fn open_documents(&self) -> Vec<(PathBuf, DocumentVersion)> {
        self.vfs
            .files()
            .filter_map(|file| {
                let document = self.vfs.open_document(file)?;
                Some((self.vfs.path(file).to_path_buf(), document.version()))
            })
            // Configuration buffers too: they are checked like PHP, and one opened while the
            // project was indexing is published by the sweep that walks this list when it ends.
            .chain(
                self.configs
                    .iter()
                    .map(|(path, held)| (path.clone(), held.version)),
            )
            .collect()
    }

    /// Files whose text may hold what `query` looks for, which is every file that could possibly
    /// reference it.
    ///
    /// Case-insensitively, because PHP resolves class and method names that way. Reading bytes is far
    /// cheaper than lowering them, and this is what turns a project-wide search from thousands of
    /// parses into a hundred.
    ///
    /// Every spelling in one pass rather than a pass each, because a target can have more than one
    /// -- a constructor is reached by `new Repo()` and by `parent::__construct()` -- and asking twice
    /// would read every file in the project twice for one question.
    ///
    /// The list comes from what the index holds, not from walking the project again. Those are the
    /// same files: a sweep can only answer about a file the index has a `FileId` for, so a file
    /// discovered here and unknown to the index was dropped a moment later anyway. Re-walking cost
    /// 477 ms of a search that had not yet looked at anything.
    ///
    /// The project's own files only. A reference from inside a dependency is not something anyone can
    /// act on, and reading 27 000 vendor files to report them would cost more than the answer is
    /// worth.
    pub fn reference_candidates(&self, query: &SweepQuery) -> Vec<PathBuf> {
        let words = WordNeedles::of(query.every_word());

        // What the index already knows, asked first. A file whose word set says the name is not
        // in it cannot hold a reference to it, so the only files left to read are the ones that
        // may -- six of 1 726 for a class name, where every one of them used to be read.
        let mut paths = Vec::new();
        for file in self.vfs.files() {
            let Some(skeleton) = self.skeleton.file(file) else {
                continue;
            };
            if !matches!(skeleton.origin(), SourceOrigin::User) {
                continue;
            }
            match skeleton.words() {
                // A file with no word set was never read into one -- a row built from an editor's
                // buffer, or an index written before this existed. It has learned nothing, so it
                // is read, which is what every file used to be.
                Some(set) if !set.may_hold_any(&words) => continue,
                _ => paths.push(self.vfs.path(file).to_path_buf()),
            }
        }

        read_matching(&paths, &candidates::TextNeedles::of(query))
    }

    /// Every place in one file that reaches `target`.
    ///
    /// One file rather than the project, so the caller decides how long to hold the lock and when to
    /// give the runtime a chance to cancel it. A sweep that answered for the whole project in one
    /// call held a read lock for half a second, which is a write lock a keystroke was waiting on --
    /// and it could not be interrupted, because a synchronous loop has no await for an abort to land
    /// on.
    ///
    /// A file the editor has open is matched from what the editor holds; the two differ exactly when
    /// someone is mid-edit, which is when this gets asked. Anything else is analysed into a scratch
    /// buffer set that this call drops, so nothing it touched outlives it -- not the index, not the
    /// open set, not the names it had to intern.
    pub fn references_in_file(&self, path: &Path, target: &ReferenceTarget) -> Vec<Reference> {
        let Some(file) = self.vfs.file_id(path) else {
            return Vec::new();
        };
        self.analysed(file, |view| collect(view, target, file))
            .unwrap_or_default()
    }

    /// Asks `question` of one file, analysed whether or not the editor has it open.
    ///
    /// The one mechanism for reaching a body that is not in a buffer, and the reason a project-wide
    /// question is affordable at all. A file the editor holds is answered from what the editor
    /// holds; the two differ exactly when someone is mid-edit, which is when this gets asked.
    /// Anything else is analysed into a scratch buffer set that this call drops, so nothing it
    /// touched outlives it -- not the index, not the open set, not the names it had to intern.
    ///
    /// Not a fallback in the sense §1.2 forbids. Nothing is asked of the index and found missing:
    /// bodies are open-file-only by design, so which of the two paths applies is decided by whether
    /// the file is open, before anything is looked up.
    ///
    /// `None` when the file cannot be read, which is a file deleted since it was indexed.
    pub fn analysed<T>(
        &self,
        file: FileId,
        question: impl FnOnce(&IndexView<'_>) -> T,
    ) -> Option<T> {
        if self.open.contains(file) {
            return Some(question(&self.view(file)));
        }

        let source = SourceText::read(self.vfs.path(file)).ok()?;
        Some(self.analysed_from(file, source.shared_text(), question))
    }

    /// The same, over text the caller already has -- what a pass over closed files hands in after
    /// reading each one once for its positions.
    pub fn analysed_from<T>(
        &self,
        file: FileId,
        text: Arc<str>,
        question: impl FnOnce(&IndexView<'_>) -> T,
    ) -> T {
        let mut scratch = OpenSet::new();
        // The project's list, so a file read for one request is lowered the same way the same file
        // would be if somebody had it open.
        scratch.set_keyed_attributes(self.skeleton.keyed_attributes().clone());
        // And a template read as PHP, for the same reason: the text was read from disk -- with the
        // files that render it beside it, which is what says what its variables are.
        let text = match self.skeleton.as_php(self.vfs.path(file), &text) {
            Some(php) => {
                self.open_renderers(file, &mut scratch);
                Arc::from(php)
            }
            None => text,
        };
        scratch.open(file, text);
        // And a `<<<TWIG` template the file keeps, with the files whose writes hand it its
        // variables -- what an open buffer gets beside it, so a closed file says the same.
        if !self.skeleton.returns().twig_inlines().is_empty() {
            let writers =
                IndexView::in_file(&self.skeleton, &scratch, file).embedded_twig_writers();
            for writer in writers {
                if writer != file
                    && !scratch.contains(writer)
                    && let Some(text) = self.renderer_text(writer)
                {
                    scratch.open(writer, text);
                }
            }
        }
        question(&IndexView::in_file(&self.skeleton, &scratch, file))
    }

    /// Whether every file the project owns is checked, or only the open ones.
    pub fn diagnoses_project(&self) -> bool {
        self.diagnose == Diagnose::Project
    }

    /// Every file the project owns that nobody has open, in path order.
    ///
    /// The open ones are the editor's: their findings come from the buffer, on the buffer's
    /// schedule, and a pass over the disk must not overwrite them with what the disk said.
    pub fn own_closed_files(&self) -> Vec<(PathBuf, FileId)> {
        let mut files = self
            .vfs
            .files()
            .filter(|&file| {
                self.vfs.origin(file) == SourceOrigin::User && !self.open.contains(file)
            })
            .map(|file| (self.vfs.path(file).to_path_buf(), file))
            .collect::<Vec<_>>();
        files.sort();
        files
    }

    /// Every PHP file the project owns below a directory, open or not, in path order.
    pub fn own_files_under(&self, directory: &Path) -> Vec<PathBuf> {
        let mut files = self
            .vfs
            .files()
            .filter(|&file| self.vfs.origin(file) == SourceOrigin::User)
            .map(|file| self.vfs.path(file))
            .filter(|path| path.starts_with(directory))
            .map(Path::to_path_buf)
            .collect::<Vec<_>>();
        files.sort();
        files
    }

    /// The namespace the autoloader expects a file at `path` to declare, if any.
    ///
    /// The first of what the rules allow, which is the most specific -- see
    /// `ProjectSkeleton::permitted_namespaces` for why there can be several and why the first is
    /// the one a caller wanting one answer takes.
    pub fn permitted_namespace(&self, path: &Path) -> Option<String> {
        self.skeleton.permitted_namespaces(path).into_iter().next()
    }

    /// Whether a file is the project's own code rather than a dependency or a stub.
    ///
    /// Asked before a rename. A sweep only reads the project's files, so renaming a declaration that
    /// lives in `vendor/` would rewrite the uses it can see and leave the dependency's own -- and
    /// every other project sharing that dependency -- naming something that no longer exists.
    pub fn is_own_code(&self, file: FileId) -> bool {
        self.skeleton
            .file(file)
            .is_some_and(|skeleton| matches!(skeleton.origin(), SourceOrigin::User))
            && !self.is_a_dependency(self.vfs.path(file))
    }

    /// Whether a file the index holds no `FileId` for is the project's own: a configuration file or
    /// a template, opened in the editor and judged by where it lives.
    ///
    /// The same two halves [`Self::is_own_code`] asks of an indexed file -- the package manager's
    /// directory, and whatever a framework keeps elsewhere -- asked of the path alone.
    pub fn owns_path(&self, path: &std::path::Path) -> bool {
        self.layout
            .as_ref()
            .is_none_or(|layout| layout.source_origin(path) == SourceOrigin::User)
            && !self.is_a_dependency(path)
    }

    /// Whether a path is code the project reads and does not own.
    ///
    /// `SourceOrigin` is the package manager's directory and nothing more elaborate, which its own
    /// doc-comment insists on -- and a framework that keeps its code elsewhere is exactly what that
    /// cannot see. Drupal's `docroot/core` is 11 256 files outside `vendor/`, so every one of them
    /// counted as the project's own: not swept, because discovery honours the gitignore that hides
    /// them, and fully checked the moment one was opened. Which is the worst of the two -- findings
    /// about code somebody cannot change, in the file they opened to read.
    ///
    /// A byte prefix rather than `Path::starts_with`, for the reason §8 records about 849 roots: a
    /// component walk here is asked per file checked, and both paths are absolute and spelled by
    /// the same code.
    pub(super) fn is_a_dependency(&self, path: &std::path::Path) -> bool {
        let path = path.as_os_str().as_encoded_bytes();
        self.dependency_paths.iter().any(|root| {
            let root = root.as_os_str().as_encoded_bytes();
            path.len() > root.len()
                && path.starts_with(root)
                && path[root.len()] == std::path::MAIN_SEPARATOR as u8
        })
    }

    /// A view for a request that is about no file in particular, like a project-wide search.
    pub fn project_view(&self) -> IndexView<'_> {
        IndexView::new(&self.skeleton, &self.open)
    }
}
