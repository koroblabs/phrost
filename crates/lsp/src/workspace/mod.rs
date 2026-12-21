mod archives;
mod buffers;
mod candidates;
pub(crate) mod composer;
mod contributions;
mod discovery;
mod ingest;
mod reading;
mod settings;
mod setup;
mod templates;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use phrost_analysis::{ReferenceTarget, SweepQuery};
use phrost_index::{OpenSet, ProjectSkeleton, WordNeedles};
use phrost_model::{FileId, Interner, LineIndex, SourceOrigin};
use phrost_project::{
    AutoloadMap, ComposerJson, PHP_EXTENSIONS, ProjectLayout, discover_php_files,
};
use phrost_stubs::StubSet;
use phrost_syntax_features::format::FormatStyle;
use phrost_vfs::{DocumentVersion, FileStamp, SourceText, Vfs};
use phrost_view::IndexView;

/// How many projects' indexes are kept on disk.
///
/// A cache entry is a megabyte or so and buys a couple of seconds on the next start, so keeping a
/// handful of the projects somebody actually works in is the whole of the benefit. Past that it is
/// storage for roots that will not be opened again.
const CACHED_PROJECTS: usize = 8;

/// The most threads a reference sweep reads on.
///
/// Higher than indexing's four because this holds nothing: a worker here reads a file, answers one
/// question about its bytes and drops them, where a lowering worker keeps an arena and a HIR. The
/// cost that caps indexing is the allocator holding each thread's high-water mark, and there is
/// none of it to hold.
const SCAN_WORKERS: usize = 8;

/// Everything the server knows about one project.
///
/// Held behind a single lock. That is not the end state — background indexing wants a finer grain,
/// and the previous attempt's single lock around everything was a real source of stalls — but a
/// coarse lock that is provably correct is the right thing to have before there is anything to
/// measure. Bootstrap deliberately takes it in short bursts rather than for the whole scan.
#[derive(Debug, Default)]
pub struct Workspace {
    layout: Option<ProjectLayout>,
    /// Open buffers of a language this server does not index but does read: a framework's own
    /// configuration files. Text only, keyed by path, and never registered in the VFS -- there is no
    /// `FileId` for a file the index holds nothing about.
    configs: std::collections::BTreeMap<PathBuf, ConfigBuffer>,
    /// Open templates as the editor holds them, keyed by path: the index holds the PHP each one's
    /// dialect made, and what pairs in a template's structure is read from what was written.
    written_templates: std::collections::BTreeMap<PathBuf, Arc<str>>,
    /// Files the editor does not hold, lowered in the open set because they render a template it
    /// does -- see `templates`.
    beside: std::collections::BTreeSet<FileId>,
    autoload: AutoloadMap,
    /// Whether composer calls this package a `project` rather than something with consumers.
    ///
    /// Read once with the rest of the manifest, and asked by one thing: a report of what nothing
    /// calls is an answer for an application and a list of its public API for a library.
    is_an_application: bool,
    /// Ids of the frameworks detected in this project, for logging.
    frameworks: Vec<&'static str>,
    /// Globals the frameworks in force set on every request, which `no-global` does not report.
    framework_globals: Vec<&'static str>,
    /// The house style to reprint a file in, when a framework named one.
    ///
    /// Held rather than asked for per request, because it is decided once by which frameworks the
    /// project has -- and asking again would mean re-probing the filesystem to format a keystroke.
    format_style: FormatStyle,
    /// The oldest PHP the project says it runs on -- composer's `require.php` -- which decides what
    /// the formatter may write as well as how it lays it out. See `FormatTarget`.
    php_floor: Option<phrost_model::PhpVersion>,
    /// The rules a reader is shown without asking, and the rules the project named either way.
    ///
    /// Built once here, from the default below and then whatever `phrost.toml` and the client's
    /// `initializationOptions` say -- see [`ProjectConfig`](phrost_project::ProjectConfig) for why
    /// there is only one place that builds it. A second place that read either source would disagree
    /// with this one, and the disagreement shows up as a rule that is off in the editor and on in the
    /// checker.
    lint: LintRules,
    /// Which files are checked and reported -- see [`Diagnose`].
    diagnose: Diagnose,
    /// What the client sent as `initializationOptions`, held verbatim until a root is fixed.
    ///
    /// Held rather than merged on arrival because it is the *last* word over a file that can only be
    /// read once there is a root to read it from -- and because the root is read again when composer
    /// changes, at which point the editor has sent nothing new and this is still what it said.
    editor_config: Option<serde_json::Value>,
    /// Why a configuration source was ignored, one reason per source that was not understood.
    config_errors: Vec<String>,
    /// The settings `set_root` last read, merged from `phrost.toml` and the editor's -- kept so a
    /// change to the file can be told apart: one that touches only `[lint]` is applied in place,
    /// and anything else reads the project again. See [`Workspace::reread_settings`].
    settings_read: Option<phrost_project::ProjectConfig>,
    /// Extensions beyond PHP's own that a framework said hold PHP.
    ///
    /// Only the contributed ones. PHP's are a constant, so [`Self::php_extensions`] can never come
    /// back empty -- which matters because "is this file PHP" now decides whether a buffer is read
    /// at all, and a server started with no root would otherwise answer no to everything.
    contributed_extensions: Vec<String>,
    /// Extensions a framework said it reads its own answers out of -- Drupal's `.yml`.
    ///
    /// Apart from the PHP ones because the two are asked opposite questions: a file with a *PHP*
    /// extension is indexed for what it declares, and a file with one of these is a reason to read
    /// the project again, because what the providers contributed was read out of it. Empty for a
    /// project with no framework, which is what keeps a plain project from watching every YAML it
    /// happens to contain.
    contributed_config_extensions: Vec<String>,
    /// Code the project reads and does not own -- see `FrameworkProject::dependency_paths`.
    dependency_paths: Vec<PathBuf>,
    /// Files a framework said hold PHP that no autoload rule names.
    ///
    /// Held for the reason the extensions are: finding them means walking the project, and a
    /// re-scan must not pay for that walk again. Paths rather than a rule, because there is no
    /// namespace to map -- these are the files a framework loads by hand.
    framework_sources: Vec<PathBuf>,
    /// Which paths are not this project's code, and which are its code whatever else says.
    ///
    /// Three sources of the first: a framework says what it generates -- a template cache, a
    /// settings file -- the project's `phrost.toml` adds to it, and `PathRules` holds the built-in
    /// names beside them. The second is the project's `include`, which outranks all of it.
    ///
    /// One value rather than two lists, because the rule is asked in two places that have to
    /// agree: discovery steps over an excluded directory and this refuses a buffer opened inside
    /// one. See `phrost_project::paths::PathRules`.
    path_rules: phrost_project::paths::PathRules,
    /// Ids the project switched on itself, so a log can say which were not found by looking.
    configured_frameworks: Vec<&'static str>,
    /// Files the watcher brought in since discovery last ran.
    ///
    /// [`Self::forget_undiscovered`] drops whatever a stored index still holds that discovery did
    /// not name, and the list it compares against is a *snapshot* taken before the pass ingested
    /// anything -- so a file that appeared during the pass is not in it. The window is the length
    /// of a bootstrap, and what fits in it is exactly what makes files appear: a `git switch`, a
    /// `composer install`, a code generator.
    ///
    /// Recorded only inside that window -- see [`Self::discovering`] -- and cleared by
    /// [`Self::forget_undiscovered`] once it has kept them, because the next walk finds them on disk
    /// and names them itself. Both halves are what bound it to one pass's worth of changes. It used
    /// to be recorded always and cleared only by a pass, and a session runs one pass at startup and
    /// then perhaps never again: every save and every file a `git switch` touched stayed here for
    /// the life of the server. Found by `tests::a_session_gives_its_memory_back`, at 83 bytes a
    /// change.
    watched_since_discovery: Vec<PathBuf>,
    /// Whether a walk has run whose list [`Self::forget_undiscovered`] has not yet settled: the
    /// window in which [`Self::watched_since_discovery`] has anything to remember. Set by
    /// [`Self::discover`], which runs under a read guard -- hence an atomic -- and before the walk,
    /// so a change landing during the walk is remembered too. A change before it needs nothing:
    /// the walk finds it on disk.
    discovering: AtomicBool,
    /// The PHP standard library, materialized on disk. Empty only if extraction failed.
    stubs: StubSet,
    /// Where a written index goes, when anywhere.
    ///
    /// `None` means this workspace does not persist one, which is what a test wants: a fixture's root
    /// is a fresh temporary directory every run, so a real cache directory would collect a file per
    /// test and never reuse one. Same decision as the stub set -- touching a real cache directory
    /// belongs to whoever constructs the server, not to the workspace.
    cache_root: Option<PathBuf>,
    /// Where a framework's archives are extracted to be read -- see `FrameworkProvider::phar_sources`.
    /// `None` for the same reason as [`Self::cache_root`], and then no archive is read.
    archive_root: Option<PathBuf>,
    /// Why an archive a framework named was not read, or was read only in part.
    unread_archives: Vec<String>,
    /// Why the standard library is missing, if it is. Surfaced as a warning rather than swallowed:
    /// without stubs every reference to `strlen` reports as undeclared, and a user who is not told
    /// why will read that as the server being broken.
    stub_error: Option<String>,
    skeleton: ProjectSkeleton,
    open: OpenSet,
    vfs: Vfs,
}

/// The lint rules in force, resolved once.
///
/// Owned rather than borrowed from a configuration value, because a caller wants a
/// [`LintSelection`](phrost_syntax_features::lint::LintSelection) and building one per request from a
/// file would mean reading the file per request.
#[derive(Clone, Debug)]
struct LintRules {
    categories: Vec<phrost_syntax_features::lint::LintCategory>,
    off: Vec<String>,
    on: Vec<String>,
}

impl Default for LintRules {
    /// The categories a reader gets unasked, decided beside the categories themselves.
    fn default() -> Self {
        Self {
            categories: phrost_syntax_features::lint::LintCategory::UNASKED.to_vec(),
            off: Vec::new(),
            on: Vec::new(),
        }
    }
}

/// Extensions a configuration rule can name. Not PHP, and read for what they *say* about PHP.
const CONFIG_EXTENSIONS: [&str; 2] = ["yml", "yaml"];

/// Whether a path is a template, which is neither PHP nor configuration and is read for a third
/// thing again: the member names it calls.
fn is_template_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            phrost_project::TEMPLATE_EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

fn is_config_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| CONFIG_EXTENSIONS.contains(&extension))
}

/// What one walk of the project found, told apart by what it is for.
#[derive(Debug, Default)]
pub struct Discovered {
    /// Files to index, with whose code each is.
    pub php: Vec<(PathBuf, SourceOrigin)>,
    /// The project's own configuration, to read for the classes it names.
    pub configuration: Vec<PathBuf>,
    /// The project's own templates, to read for the members they call. See `install_template_words`.
    pub templates: Vec<PathBuf>,
}

/// An open configuration buffer: its text, and the revision the editor says it is.
#[derive(Debug)]
struct ConfigBuffer {
    text: Arc<str>,
    version: DocumentVersion,
}

/// What [`Workspace::set_document`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DocumentUpdate {
    Applied,
    /// Not PHP, but a configuration file some framework reads. Its text is held so a request in it
    /// can be answered and its keys checked against the catalogs; nothing was indexed.
    Held,
    /// Not a language this server reads, so nothing was held and nothing should be published.
    Ignored,
    /// A newer revision was already held, so nothing changed.
    Stale {
        held: DocumentVersion,
    },
}

/// What one watched change did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WatchedOutcome {
    /// Not a file this project indexes, or one whose open buffer is authoritative.
    Ignored,
    Reindexed,
    Removed,
    /// A framework's configuration changed, so what is contributed may have.
    ConfigurationChanged,
    /// The project's own `phrost.toml` changed: asked again with
    /// [`Workspace::reread_settings`], because most of what it says is about what is reported
    /// rather than about what is indexed.
    SettingsChanged,
    /// One of composer's files changed, so where the code is may have changed too -- or may be
    /// about to, if the file was the lock of a run still installing.
    ComposerChanged,
}

/// What reading `phrost.toml` again found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reread {
    /// The same settings, written again -- an editor saving an unchanged buffer.
    Unchanged,
    /// Only `[lint]` changed, and the new rules are in force: what each file reports has to be
    /// asked again, and nothing indexed has changed.
    Lint,
    /// Something that decides what is indexed or how it is read changed, or the file no longer
    /// reads: the project has to be read again from nothing.
    Everything,
}

/// One place a declaration is used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Reference {
    pub file: FileId,
    pub range: phrost_model::TextRange,
}

/// Answers `question` for every item, on every core the machine has, in order.
///
/// The sweep's own parallelism, shared by the two things it does: reading candidate files, and
/// analysing the ones that survive. Both are the same shape -- a pure question of one path, whose
/// answer does not depend on the others -- and on a reference sweep the second is now the larger:
/// parsing and lowering 124 candidates is 39.7 ms of a 42.3 ms answer, against 2.7 ms of actually
/// looking for the references in them.
///
/// Chunked and concatenated in order rather than work-stolen, because a client shows locations in
/// the order they arrive and an answer that reshuffles itself between two identical requests reads
/// as a bug.
pub(crate) fn in_parallel<I: Sync, T: Send>(
    items: &[I],
    question: impl Fn(&I) -> Vec<T> + Sync,
) -> Vec<T> {
    let workers = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1)
        .min(SCAN_WORKERS)
        .min(items.len().max(1));

    if workers <= 1 {
        return items.iter().flat_map(&question).collect();
    }

    let per = items.len().div_ceil(workers);
    let question = &question;
    std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(per)
            .filter_map(|chunk| {
                // `spawn_scoped` and not `scope.spawn`, which `deep_stacks` forbids outright --
                // and here it is not a formality: this one lowers PHP, which is the recursion the
                // check exists for.
                std::thread::Builder::new()
                    .name("phrost-sweep".to_owned())
                    .stack_size(phrost_model::DEEP_RECURSION_STACK)
                    .spawn_scoped(scope, move || {
                        chunk.iter().flat_map(question).collect::<Vec<_>>()
                    })
                    .ok()
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .flatten()
            .collect()
    })
}

/// The paths whose bytes may hold what `needles` look for.
///
/// The reading is the whole cost and the matching is none of it, which is not what it looks like:
/// scanning for a name is megabytes of `eq_ignore_ascii_case`, and stubbing the match out while
/// leaving the read in measured 26-29 ms against 29 ms with it. On this platform a file is its
/// `open()` -- 21 us against 2.5 us for a `stat` -- so what is left divides by cores and by
/// nothing else. Most files never reach here at all now; see [`WordSet`](phrost_index::WordSet).
fn read_matching(paths: &[PathBuf], needles: &candidates::TextNeedles) -> Vec<PathBuf> {
    in_parallel(paths, |path| {
        match std::fs::read(path).is_ok_and(|bytes| needles.found_in(&bytes)) {
            true => vec![path.clone()],
            false => Vec::new(),
        }
    })
}

/// Appends every reference one file holds.
fn collect(view: &IndexView<'_>, target: &ReferenceTarget, file: FileId) -> Vec<Reference> {
    phrost_analysis::references_in(view, target)
        .into_iter()
        .map(|range| Reference { file, range })
        .collect()
}

/// What identifies the build that derived an index.
///
/// The running executable's size and modification time. Not a version constant, because the thing
/// that invalidates a stored index is any change to the code that derives it -- and most of those
/// are not changes anybody would think to bump a version for. A rebuilt binary has a new
/// modification time, so a rebuilt server never reuses rows a different one wrote.
///
/// Zero when the executable cannot be found, which makes every start cold. That is the safe
/// direction: the alternative is reusing rows that may have been derived by other code.
///
/// Wrong only in the harmless direction. Copying the same binary elsewhere changes its timestamp and
/// costs one cold start; nothing makes two *different* builds look alike, because a build writes the
/// file.
fn build_stamp() -> u64 {
    let Ok(exe) = std::env::current_exe() else {
        return 0;
    };
    let Ok(stat) = std::fs::metadata(&exe) else {
        return 0;
    };
    let modified = stat
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos() as u64);
    modified ^ stat.len().rotate_left(32)
}

/// Which files are checked and reported.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Diagnose {
    /// Every file the project owns, in the background once the index is ready and again when a file
    /// changes on disk -- and the open ones as they are typed in.
    #[default]
    Project,
    /// Only what the editor has open. What `[diagnostics] project = false` asks for.
    OpenOnly,
}
