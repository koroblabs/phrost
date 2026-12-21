//! The documents an editor holds and the files that change on disk under it: opening, editing and
//! closing a buffer, a watched change, and what the workspace counts as a file it indexes.

use super::*;

impl Workspace {
    /// Records an opened or changed buffer, and re-indexes the file from that text.
    ///
    /// Both the skeleton and the open set are updated from the same string, so the two tiers cannot
    /// describe different revisions of one file.
    ///
    /// A revision older than the one already held is ignored, and the return value says so. The
    /// protocol promises ordered notifications per document, so this should never fire — which is
    /// exactly why it is worth having: if it ever does, the alternative is an index that has quietly
    /// gone backwards while the editor shows something else, and nothing downstream could tell.
    pub fn set_document(
        &mut self,
        path: &Path,
        text: Arc<str>,
        version: DocumentVersion,
    ) -> DocumentUpdate {
        // A client may be configured to send this server every buffer of a language it does not
        // read. Zed's extension registers YAML alongside PHP -- deliberately, because Drupal and
        // Symfony declare their services there and a later feature will want them -- and until
        // something reads YAML, holding one costs a parse of non-PHP text on every keystroke and a
        // buffer's worth of resident bytes that the memory rule says should be PHP.
        //
        // Held as text and nothing more, because the two tiers are updated from this one string: a
        // file ingested here is a file the skeleton claims declarations for, and a `services.yml`
        // declares no PHP. What reads it is `IndexView::config_reference_at`, which takes the text
        // and an offset and asks the catalogs -- no parse, no HIR, no claim on any name.
        if !self.is_indexable(path) {
            if !self.reads_configuration(path) {
                return DocumentUpdate::Ignored;
            }
            if let Some(held) = self.configs.get(path)
                && held.version > version
            {
                return DocumentUpdate::Stale { held: held.version };
            }
            // What a template includes is read from the buffer while it is open, so a part it
            // starts including finds its variables without waiting for the next start.
            if self.project_view().covers_configuration(
                path.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(""),
            ) && path.extension().is_some_and(|ending| ending == "twig")
            {
                self.skeleton
                    .set_twig_includes(path, phrost_view::twig::included_template_names(&text));
            }
            self.configs
                .insert(path.to_path_buf(), ConfigBuffer { text, version });
            // A template's variables are read where the arrays rendering it are written, so those
            // files are lowered beside it while it is open -- as they are for one read as PHP.
            self.settle_renderers();
            return DocumentUpdate::Held;
        }
        // A template is held as the PHP its dialect makes of it, which is as long as the buffer and
        // keeps its lines -- so every position the client sends means the same thing in both.
        let written = Arc::clone(&text);
        let text: Arc<str> = match self.skeleton.as_php(path, &text) {
            Some(php) => Arc::from(php),
            None => text,
        };

        // Whatever discovery decided, and a fresh guess only for a file discovery never saw.
        // `source_origin` reads the `vendor/` prefix and nothing else -- deliberately, because
        // anything cleverer guesses at a layout composer lets a project choose -- so recomputing it
        // here **demoted** every file whose origin came from somewhere richer. A stub lives in a
        // cache directory outside the project entirely and so came back `User`: body-lowered
        // against the memory rule and fully checked, which is why cmd-clicking into `date.php`
        // published 222 `doc-missing-tags` about a file nobody can edit. Drupal's core, outside
        // `vendor/` and marked by the dependency walk, came back `User` the same way.
        let origin = match self.vfs.file_id(path) {
            Some(known) => self.vfs.origin(known),
            None => self
                .layout
                .as_ref()
                .map_or(SourceOrigin::User, |layout| layout.source_origin(path)),
        };
        let file = self.vfs.register(path, origin);

        if let Some(open) = self.vfs.open_document(file)
            && open.version() > version
        {
            return DocumentUpdate::Stale {
                held: open.version(),
            };
        }

        // Opened before ingested, and ingested from what opening produced. Both tiers want this
        // file's HIR with bodies, and lowering the same text twice is the whole cost of opening a
        // buffer paid over again. Only for an origin ingest would have body-lowered anyway: an open
        // vendor file keeps the declaration-only path, or the memory rule would start depending on
        // which files somebody happens to have open.
        self.open.open(file, Arc::clone(&text));
        let source = SourceText::new(Arc::clone(&text));
        match self.open.get(file).filter(|_| origin.wants_full_analysis()) {
            Some(open) => {
                self.skeleton
                    .ingest_lowered(file, path, origin, &text, source.stamp(), open.hir())
            }
            None => self.skeleton.ingest(file, path, origin, &text),
        }
        self.vfs.open(file, source, version);
        if self.is_template(path) {
            self.written_templates.insert(path.to_path_buf(), written);
        }
        self.settle_renderers();

        DocumentUpdate::Applied
    }

    /// Forgets a buffer.
    ///
    /// Nothing else happens: no disk read, no re-analysis. The skeleton already knows what the file
    /// declares, so closing is pure forgetting — the previous attempt did a synchronous read here
    /// under a write lock, which is where "closing a file hangs the editor" came from.
    pub fn close_document(&mut self, path: &Path) {
        self.configs.remove(path);
        self.written_templates.remove(path);
        if let Some(file) = self.vfs.file_id(path) {
            self.open.close(file);
            self.vfs.close(file);
        }
        self.settle_renderers();
    }

    /// Whether any framework said it reads a file named like this one that is not PHP: a
    /// configuration file, or a Twig template its loader names.
    ///
    /// The gate on holding a buffer at all, and it is the framework's own list rather than a
    /// hardcoded `.yml`: a project with no framework detected holds nothing, and one whose framework
    /// reads five kinds of file holds those five. So a client that routes every YAML buffer here --
    /// which Zed's extension does -- costs a suffix comparison per open and no bytes.
    pub(super) fn reads_configuration(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        self.project_view().covers_configuration(name)
    }

    /// The text of a template held beside an open one: a template including it.
    pub fn held_template_text(&self, path: &Path) -> Option<&str> {
        self.open.template_text(path)
    }

    /// The text of an open configuration buffer, if this is one.
    pub fn config_text(&self, path: &Path) -> Option<&Arc<str>> {
        self.configs.get(path).map(|held| &held.text)
    }

    // --- changes made outside the editor ---

    /// Applies one filesystem change the client reported.
    ///
    /// This is the path that keeps the index honest across a `git switch`, a `composer install`, or
    /// a file written by a build script. Without it the index silently describes a checkout that no
    /// longer exists, and every answer afterwards is about the wrong code — with nothing to hint at
    /// why.
    pub fn apply_watched_change(&mut self, path: &Path, removed: bool) -> WatchedOutcome {
        // Composer's own files decide where all the code is and which namespaces map where. A
        // change to one of them invalidates discovery itself, not one file's contents, so it is
        // reported for the caller to act on rather than patched up here -- and reported apart from
        // the rest, because the caller has to ask whether composer is still running.
        if Self::is_composer_file(path) || self.is_dependency_directory(path) {
            return WatchedOutcome::ComposerChanged;
        }
        if self.is_framework_configuration(path) {
            return WatchedOutcome::ConfigurationChanged;
        }
        if self.is_settings_file(path) {
            return WatchedOutcome::SettingsChanged;
        }

        if !self.is_indexable(path) {
            // A template: what it includes, and its text where one open includes it. An open
            // buffer is the editor's and is left alone, as an open PHP file is.
            if is_template_extension(path) && !self.configs.contains_key(path) {
                self.refresh_template(path);
            }
            return WatchedOutcome::Ignored;
        }

        // An open buffer is what the person is looking at, and the editor owns its contents. A disk
        // change underneath it is not ours to apply: doing so would replace what is on screen with
        // what is on disk, and the editor will send `didChange` itself if it reloads.
        if let Some(file) = self.vfs.file_id(path)
            && self.open.contains(file)
        {
            return WatchedOutcome::Ignored;
        }

        if removed {
            if let Some(file) = self.vfs.file_id(path) {
                self.skeleton.remove(file);
                return WatchedOutcome::Removed;
            }
            return WatchedOutcome::Ignored;
        }

        let origin = self
            .layout
            .as_ref()
            .map_or(SourceOrigin::User, |layout| layout.source_origin(path));
        self.ingest_from_disk(path, origin);
        // Remembered until the walk being settled names it -- see the field. Without this the tail
        // of a bootstrap running beside the watcher drops the file again, and a class that is there
        // on disk reads as undefined with nothing to correct it. Outside a pass there is no tail to
        // survive, and nothing to remember.
        if *self.discovering.get_mut() {
            self.watched_since_discovery.push(path.to_path_buf());
        }
        WatchedOutcome::Reindexed
    }

    /// Whether a path is this project's own `phrost.toml`, the one at the root.
    ///
    /// Watched because a setting that only takes effect on a restart is a setting people believe
    /// does not work: the file is read once by [`Self::set_root`], and until it was watched a person
    /// switching a rule off saw nothing change and had no way to tell that from the rule being
    /// broken. The editor's `initializationOptions` never had the problem, because a client re-sends
    /// those by restarting the server. What a change costs is [`Self::reread_settings`]'s to say.
    ///
    /// Only the one at the root, because that is the only one read. A `phrost.toml` deeper in the
    /// tree is somebody else's file and must not cost a reindex.
    fn is_settings_file(&self, path: &Path) -> bool {
        path.file_name()
            .is_some_and(|name| name == phrost_project::CONFIG_FILE)
            && self
                .layout
                .as_ref()
                .and_then(|layout| path.parent().map(|parent| parent == layout.root()))
                .unwrap_or(false)
    }

    /// Whether a framework reads this file to decide what it contributes, so that a change to it
    /// reads the project again.
    ///
    /// The contributions are read once, by `set_root`: a service id added to a `services.yml`, a
    /// route added to a `routing.yml` or a module added to the project is invisible to every answer
    /// until the providers are asked again, and a person who has just written the id reads that as
    /// the server not knowing about their code. Nothing smaller will do -- a provider reads its
    /// whole docroot to answer one question, so there is no such thing as re-reading one of its
    /// files.
    ///
    /// By extension and not by name, for the reason
    /// [`configuration_extensions`](phrost_framework::FrameworkProvider::configuration_extensions)
    /// gives: the names are spread across the provider's own modules and a second list of them
    /// would go stale. An excluded path is still excluded -- a generated cache full of YAML is not
    /// somebody declaring a service.
    pub(super) fn is_framework_configuration(&self, path: &Path) -> bool {
        !self.contributed_config_extensions.is_empty()
            && path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    self.contributed_config_extensions
                        .iter()
                        .any(|candidate| candidate.eq_ignore_ascii_case(extension))
                })
            && !self.is_excluded(path)
    }

    /// Every extension that holds PHP: the language's own, plus what a framework added.
    pub(super) fn php_extensions(&self) -> impl Iterator<Item = &str> {
        PHP_EXTENSIONS
            .iter()
            .copied()
            .chain(self.contributed_extensions.iter().map(String::as_str))
    }

    /// Whether `path` is a template a framework reads as PHP: read for what it reaches, and not
    /// checked, since a finding there would be about markup turned into PHP rather than about code
    /// somebody wrote.
    pub fn is_template(&self, path: &Path) -> bool {
        self.skeleton.is_template(path)
    }

    /// Whether a path has an extension this project indexes.
    pub fn is_indexable(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                self.php_extensions()
                    .any(|candidate| candidate.eq_ignore_ascii_case(extension))
            })
            && !self.is_excluded(path)
    }

    /// Whether this path is one the project does not own -- see `PathRules`.
    ///
    /// The same predicate discovery walks with, so a directory that is skipped is also a buffer
    /// that is refused. Two copies of it would let a file be indexed and then declined.
    pub(super) fn is_excluded(&self, path: &Path) -> bool {
        self.path_rules.skips(path)
    }

    /// Glob patterns worth asking the client to watch.
    ///
    /// Derived from the extensions this project indexes, so a framework that contributed one gets
    /// watched too without anything here knowing which framework it was.
    pub fn watch_globs(&self) -> Vec<String> {
        let mut globs = self
            .php_extensions()
            .map(|extension| format!("**/*.{extension}"))
            .collect::<Vec<_>>();

        globs.push("**/composer.json".to_owned());
        globs.push("**/composer.lock".to_owned());
        // The dependency directory itself, appearing or going: see `is_dependency_directory`. A
        // glob and not a rooted pattern, because a client that roots a watch at a directory loads
        // everything under it -- and the directory's own entry is one every client already keeps.
        if let Some(name) = self
            .layout
            .as_ref()
            .and_then(|layout| layout.vendor_dir().file_name())
            .and_then(|name| name.to_str())
        {
            globs.push(format!("**/{name}"));
        }
        // Not composer's records under `vendor/`: a glob that starts with `**` is one a client may
        // answer from the tree it already keeps, and an ignored `vendor/` is not in it. Those are
        // watched from the directory they live in -- see `composer_records`.
        // What a framework said it reads, and nothing when none did: a project with no framework
        // must not ask its client to report every YAML it happens to contain, and one with a
        // framework has to hear about the file that declares its services.
        globs.extend(
            self.contributed_config_extensions
                .iter()
                .map(|extension| format!("**/*.{extension}")),
        );
        // Not the project's own `phrost.toml`, which is no glob at all: see `settings_file`.
        globs
    }

    /// The one `phrost.toml` that is read, for the client to watch where it is.
    ///
    /// Not a glob. A bare `phrost.toml` was sent as one, and Zed roots a string glob at a worktree
    /// only through an absolute prefix or a leading `**/` -- so it watched nothing, and a person
    /// editing the file saw the server read it at startup and never again. Not `**/phrost.toml`
    /// either: a nested one is somebody else's file and is read by nothing.
    pub fn settings_file(&self) -> Option<PathBuf> {
        Some(
            self.layout
                .as_ref()?
                .root()
                .join(phrost_project::CONFIG_FILE),
        )
    }

    /// Forgets the indexed project, keeping open buffers.
    ///
    /// Used before re-reading configuration: what was discovered is no longer trustworthy, and the
    /// open buffers are, because the editor is still the authority on those.
    pub fn reset_index(&mut self) {
        self.format_style = FormatStyle::default();
        self.lint = LintRules::default();
        self.config_errors.clear();
        self.unread_archives.clear();
        self.settings_read = None;
        // What the editor said is deliberately kept. The client sent it once, at `initialize`, and it
        // is not going to send it again because a `composer.json` changed -- so clearing it here would
        // silently drop a person's settings partway through a session, which is the worst shape this
        // failure can take: it works until something unrelated happens.
        self.skeleton.adopt(ProjectSkeleton::new());
        self.autoload = AutoloadMap::default();
        self.frameworks.clear();
        self.framework_globals.clear();
        self.configured_frameworks.clear();
        self.contributed_extensions.clear();
        self.contributed_config_extensions.clear();
        self.framework_sources.clear();
        self.path_rules = phrost_project::paths::PathRules::default();
        // The paths were about the *previous* discovery, and this is a reconfiguration -- where the
        // code lives may have moved, so keeping a path from before it would exempt a file from a
        // list that no longer describes the project.
        self.watched_since_discovery.clear();
        *self.discovering.get_mut() = false;
        // Cleared here and not by `adopt`, because this is the one caller that means it: the
        // configuration is about to be read again, and a framework that has been removed from the
        // project must not keep speaking for it.
        *self.skeleton.returns_mut() = phrost_index::ReturnContracts::default();
        // Both halves, because both were installed together and a list only one of them still holds
        // is how the open and the closed reading of one file come to disagree.
        self.skeleton
            .set_keyed_attributes(phrost_index::KeyedAttributes::default());
        self.open
            .set_keyed_attributes(phrost_index::KeyedAttributes::default());
    }
}
