//! Indexing files from disk, forgetting the ones discovery no longer finds, and the disk cache.

use super::*;

impl Workspace {
    /// Indexes one file from disk.
    ///
    /// A read failure is not an error worth reporting: a file can vanish between discovery and
    /// ingestion, and the right response is to index the rest of the project.
    pub fn ingest_from_disk(&mut self, path: &Path, origin: SourceOrigin) {
        let Ok((source, fingerprint)) = SourceText::read_with_fingerprint(path) else {
            return;
        };
        let file = self.vfs.register(path, origin);
        match self.skeleton.as_php(path, source.text()) {
            Some(php) => self.skeleton.ingest(file, path, origin, &php),
            None => self.skeleton.ingest(file, path, origin, source.text()),
        }
        self.refresh_renderer(file);
        // Read from disk, so the next start may trust the metadata for this file too.
        self.skeleton.set_fingerprint(file, fingerprint);
    }

    /// Takes a batch of discovered files into the index, reading and lowering them in parallel.
    ///
    /// The batch rather than the file is the unit because parallelism needs one: reading and
    /// lowering are 90 % of a cold start and touch nothing shared, while the claim that follows
    /// touches the interner, the catalog and the member tables. Registering each file's id here
    /// keeps the vfs out of the index crate, and costs 16 ms of the 2.92 s indexing thirty thousand
    /// files used to take. See [`phrost_index::ProjectSkeleton::ingest_batch`].
    ///
    /// `reuse` asks each file whether the index already describes exactly its bytes, which is what
    /// separates a warm start from a cold one. The read happens either way -- indexing has to read
    /// a file to parse it and checking has to read it to hash it -- so what a hit saves is the
    /// parse, the lowering and the collecting, which is most of what a cold start costs.
    ///
    /// Compared by content hash and not by modification time. A timestamp lies in both directions:
    /// a checkout restores an old file with a new time, and a build writes the same bytes back. A
    /// wrong answer here is a stale index, which is the worst thing this project can ship.
    ///
    /// Returns how many rows were reused, and how that was known.
    pub fn ingest_batch(
        &mut self,
        batch: &[(PathBuf, SourceOrigin)],
        reuse: bool,
    ) -> phrost_index::Reused {
        let registered: Vec<FileId> = batch
            .iter()
            .map(|(path, origin)| self.vfs.register(path, *origin))
            .collect();
        let files: Vec<phrost_index::BatchFile<'_>> = batch
            .iter()
            .zip(&registered)
            .map(|((path, origin), &file)| phrost_index::BatchFile {
                file,
                path,
                origin: *origin,
            })
            .collect();
        self.skeleton.ingest_batch(&files, reuse)
    }

    /// Drops whatever a loaded index still holds for files the project no longer has.
    ///
    /// A cache describes a checkout that has since moved on. A file that was deleted has to leave
    /// the catalog with it, or its class keeps resolving to a path that is not there.
    pub fn forget_undiscovered(&mut self, discovered: &[(PathBuf, SourceOrigin)]) {
        let live = discovered
            .iter()
            .filter_map(|(path, _)| self.vfs.file_id(path))
            // A buffer the editor has open is live whether discovery returned it or not. Discovery
            // is autoload-driven, so a scratch file outside every source root is not in it -- and
            // dropping one here is how a file's own classes came to report as undefined in the very
            // file that declares them.
            .chain(self.vfs.files().filter(|file| self.open.contains(*file)))
            // And a file the watcher brought in since the snapshot was taken, which is the same
            // kind of fact as an open buffer: something the index holds that discovery's list
            // predates. See `watched_since_discovery`.
            .chain(
                self.watched_since_discovery
                    .iter()
                    .filter_map(|path| self.vfs.file_id(path)),
            )
            .collect::<Vec<_>>();
        self.skeleton.retain_files(&live);
        // Their purpose is served: the next walk finds them on disk and names them itself, so
        // keeping them would be a list that only grows. Cleared here rather than by `discover`,
        // which is `&self` on purpose -- it runs under a read guard so a walk of thirty thousand
        // files does not block the keystroke waiting to write.
        self.watched_since_discovery.clear();
        *self.discovering.get_mut() = false;
    }

    /// Puts every open buffer back into the index, from the text the editor last sent.
    ///
    /// For the steps that replace the skeleton underneath the editor. Loading a cache adopts a
    /// stored one, and forgetting the undiscovered drops what discovery did not name; a buffer
    /// opened before either is gone from the index afterwards while it is still on screen, and the
    /// symptom is a file whose own declarations read as undefined until one character is typed --
    /// that keystroke being the edit that ingests it again.
    ///
    /// From the open set rather than from disk, for the two reasons that matter: the buffer may hold
    /// unsaved edits, which are what the person is looking at, and it is already lowered.
    pub fn reingest_open_documents(&mut self) {
        let open = self
            .vfs
            .files()
            .filter(|file| self.open.contains(*file))
            .collect::<Vec<_>>();

        for file in open {
            let path = self.vfs.path(file).to_path_buf();
            let Some(text) = self
                .vfs
                .open_document(file)
                .map(|document| document.source().shared_text())
            else {
                continue;
            };
            let origin = self
                .layout
                .as_ref()
                .map_or(SourceOrigin::User, |layout| layout.source_origin(&path));

            match self.open.get(file).filter(|_| origin.wants_full_analysis()) {
                Some(open) => self.skeleton.ingest_lowered(
                    file,
                    &path,
                    origin,
                    &text,
                    FileStamp::of(text.as_bytes()),
                    open.hir(),
                ),
                None => self.skeleton.ingest(file, &path, origin, &text),
            }
        }
    }

    /// Reads a previously written index, if there is one for this project.
    ///
    /// Loaded whole and then checked file by file, rather than trusted: the ids, the interner and the
    /// type table all have to be the ones the stored member rows were written against, so the loaded
    /// index *is* the index -- and every file in it is re-read and re-ingested unless its bytes hash
    /// the same. A cache for a checkout that has entirely moved on costs one read and saves nothing,
    /// which is the right shape for the failure.
    pub fn load_cache(&mut self) {
        let Some(path) = self.cache_path() else {
            return;
        };
        // Streamed rather than read whole. A 46 MB `Vec` to decode from is an allocation macOS
        // keeps rather than returns, and `vmmap` showed it as most of the 56.6 MB of
        // empty-but-dirty large regions a warm server was holding. Not buffered here: the codec's
        // reader keeps its own window over the source and reads it in large pieces.
        let Ok(mut source) = std::fs::File::open(&path) else {
            return;
        };
        let Ok(len) = source.metadata().map(|found| found.len()) else {
            return;
        };

        // Ids come from this session's VFS, so paths are registered as they are read -- which is what
        // makes a loaded entry findable by the id the ingest loop will use for the same path.
        let origin = |path: &Path| {
            self.layout
                .as_ref()
                .map_or(SourceOrigin::User, |layout| layout.source_origin(path))
        };
        // The rules this session ingests under: installed by `set_root`, before this runs. An index
        // stored under any others holds rows a file would not produce now, however unchanged its
        // bytes are.
        let rules = self.skeleton.rules_fingerprint();
        let vfs = &mut self.vfs;
        let Some(loaded) =
            ProjectSkeleton::decode(&mut source, len, build_stamp(), rules, |path| {
                vfs.register(path, origin(path))
            })
        else {
            return;
        };

        // Adopted rather than assigned: what a cache holds is what files said, and the framework
        // contracts installed by `set_root` are not that. An assignment here would drop them, and
        // nothing would report it -- the project would simply be checked as if no framework were
        // present, on exactly the runs where the cache worked.
        self.skeleton.adopt(loaded);
        if let Some(layout) = self.layout.as_ref() {
            // The stored root is this project's, but the display paths are derived from it and the
            // live layout is the authority on where the project is.
            self.skeleton.set_root(layout.root());
        }
    }

    /// Clears out cached indexes that can never be read again, and caps what is left.
    ///
    /// On the way in, not on the way out: a server that is killed never gets to tidy up, and being
    /// killed is the normal end of an editor session. Reported by the caller, because a cache that
    /// quietly grew to most of a gigabyte is exactly the thing nobody notices.
    pub fn prune_cache(&self) -> phrost_index::cache::Pruned {
        match self.cache_root.as_ref() {
            Some(root) => phrost_index::cache::prune(root, build_stamp(), CACHED_PROJECTS),
            None => phrost_index::cache::Pruned::default(),
        }
    }

    /// Writes the index for next time, and reports whether it went.
    ///
    /// A failure is not worth telling anyone about: a cache that cannot be written costs the seconds
    /// it was going to save, and a read-only or full disk is not this program's business.
    pub fn store_cache(&self) -> bool {
        let Some(path) = self.cache_path() else {
            return false;
        };
        phrost_index::cache::store(&path, |sink| self.skeleton.write_to(sink, build_stamp()))
            .is_ok()
    }

    /// Where this project's index lives, keyed by its root.
    ///
    /// Under the user's cache directory rather than in the project: an index is derived data in this
    /// build's private format, and a directory `git status` reports on is the wrong home for either.
    pub(super) fn cache_path(&self) -> Option<PathBuf> {
        // The project's identity rather than its root: two spellings of one directory are one
        // project, and this is the only place that has to know it. See `ProjectLayout::identity`.
        let root = self.layout.as_ref()?.identity();
        let digest = blake3::hash(root.to_string_lossy().as_bytes()).to_hex();
        Some(
            self.cache_root
                .as_ref()?
                .join(format!("{}.phrost", &digest[..16])),
        )
    }

    pub fn mark_ready(&mut self) {
        self.skeleton.mark_ready();
    }

    pub fn is_ready(&self) -> bool {
        self.skeleton.state().is_ready()
    }

    pub fn indexed_file_count(&self) -> usize {
        self.skeleton.file_count()
    }

    // --- document sync ---
}
