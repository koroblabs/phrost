//! Making a workspace and pointing it at a project: the stub set, the editor's settings, and the
//! root whose layout, autoload map and configuration decide everything after.

use super::*;

impl Workspace {
    /// A workspace over project code and the PHP standard library.
    ///
    /// The stub set is passed in rather than installed here so that the decision to touch a real
    /// cache directory belongs to whoever constructs the server. A test wants
    /// [`StubSet::empty`](phrost_stubs::StubSet::empty) and no disk at all.
    pub fn new(stubs: StubSet) -> Self {
        Self {
            stubs,
            cache_root: dirs::cache_dir().map(|dir| dir.join("phrost").join("index")),
            archive_root: dirs::cache_dir().map(|dir| dir.join("phrost").join("phar")),
            ..Self::default()
        }
    }

    /// The same, writing its index somewhere the caller chose. What a test uses.
    pub fn caching_in(stubs: StubSet, cache_root: impl Into<PathBuf>) -> Self {
        let cache_root = cache_root.into();
        Self {
            stubs,
            archive_root: Some(cache_root.join("phar")),
            cache_root: Some(cache_root),
            ..Self::default()
        }
    }

    /// The same, reporting why the standard library is unavailable instead of carrying it.
    pub fn without_stubs(reason: String) -> Self {
        Self {
            stub_error: Some(reason),
            ..Self::default()
        }
    }

    /// Records what the client sent as `initializationOptions`, before the root is fixed.
    ///
    /// Separate from [`Self::set_root`] because the two arrive from different places -- the settings
    /// from the `initialize` request, the root from whichever of its fields carries one -- and because
    /// a caller with no editor at all (the checker, the perf sweep) must not have to pass `None` to
    /// say so. It has to be called first either way: the root is what makes the settings resolvable.
    pub fn set_editor_config(&mut self, settings: Option<serde_json::Value>) {
        self.editor_config = settings;
    }

    /// Fixes the project root and reads composer's autoload configuration.
    ///
    /// Configuration only: no PHP is read here, so a project whose `composer.json` is missing or
    /// broken still gets a working server over whatever it can discover.
    /// Returns the root as the layout resolved it, which is not always what was passed in.
    ///
    /// Handed back rather than left to be asked for, because three commands took the argument they
    /// were given and kept using it: a relative root is made absolute on the way in, so every path
    /// the index holds is absolute, and a caller still holding `.` printed whole paths where it
    /// meant short ones and looked for a file nobody had indexed.
    pub fn set_root(&mut self, root: PathBuf) -> &Path {
        let layout = ProjectLayout::new(root);
        let mut interner = Interner::new();

        self.php_floor = None;
        if let Ok(composer) = ComposerJson::load(&layout.root().join("composer.json")) {
            self.php_floor = composer.php_version();
            composer.apply_to(&mut interner, &mut self.autoload);
            self.is_an_application = composer.is_an_application();
            self.skeleton.set_is_an_application(self.is_an_application);
        }
        self.skeleton.set_php_floor(self.php_floor);
        phrost_project::load_generated_autoload(&mut interner, &mut self.autoload, &layout);

        // Composer is not the only thing that decides where PHP lives, and the generic layer must
        // not be taught which frameworks exist -- so it asks. What comes back is ordinary autoload
        // configuration and extra file extensions; nothing here knows whose they are.
        // First, because three of its settings decide what is *indexed* rather than how a finding
        // is reported: which frameworks are on, and which directories are skipped or taken back.
        // The rest is applied at the end, where it always was -- see the comment there for why that
        // is the one place any of it lands.
        let (config, config_errors) =
            phrost_project::ProjectConfig::resolve(layout.root(), self.editor_config.as_ref());
        self.config_errors = config_errors;
        self.settings_read = Some(config.clone());

        self.contributed_extensions.clear();
        self.contributed_config_extensions.clear();
        self.dependency_paths.clear();
        self.framework_sources.clear();
        self.configured_frameworks.clear();
        // Contributed per provider and added to rather than replaced, so a re-read has to drop the
        // previous run's before the providers speak again.
        self.skeleton.forget_run_supertypes();
        let mut excluded_paths = config.excluded_paths(layout.root());
        // Collected across every provider and installed once, because it has to be in place before
        // the first file is lowered: a declaration lowered without it carries no literal, and
        // nothing later would go back and look again.
        let mut keyed_attributes: Vec<&'static str> = Vec::new();
        let mut entered_arguments: Vec<&'static str> = Vec::new();
        // Before the providers and outside the loop: what PHP guarantees about its own standard
        // library holds whether or not a framework was detected, and the project this was found on
        // has none.
        self.skeleton.returns_mut().install_language_contracts();
        // Detected, plus whatever the project named. Added and not substituted: a project saying
        // `drupal` has said nothing about the `symfony` beside it. A provider reached twice
        // contributes twice, and every contribution is a set or a de-duplicated list, so naming one
        // that was already detected changes nothing.
        let mut providers = phrost_framework::detect(layout.root());
        if let Some(named) = config.framework.as_deref() {
            let (found, unknown) = phrost_framework::named(named);
            for provider in found {
                if !providers.iter().any(|seen| seen.id() == provider.id()) {
                    self.configured_frameworks.push(provider.id());
                    providers.push(provider);
                }
            }
            // Said out loud, because a misspelling here turns a framework's whole knowledge off and
            // looks exactly like the feature not working.
            if !unknown.is_empty() {
                // Not named after `phrost.toml`, because the same setting arrives from a client's
                // `initializationOptions` and naming the wrong file sends somebody to edit it.
                self.config_errors.push(format!(
                    "unknown framework {} -- known: {}",
                    unknown.join(", "),
                    phrost_framework::known_ids().join(", ")
                ));
            }
        }
        let mut filling: Vec<&'static str> = Vec::new();
        let mut std_class_items: Vec<(&'static str, &'static str)> = Vec::new();
        for provider in providers {
            filling.extend(provider.filled_by_attributes());
            std_class_items.extend(
                provider
                    .std_class_items()
                    .iter()
                    .map(|item| (item.class, item.method)),
            );
            self.install(
                provider,
                layout.root(),
                &mut interner,
                &mut keyed_attributes,
                &mut entered_arguments,
                &mut excluded_paths,
            );
        }
        // After the loop, because a framework's exclusions and the project's are one list to the
        // reader -- and the project's `include` outranks both.
        self.path_rules = phrost_project::paths::PathRules::new(
            excluded_paths,
            config.included_paths(layout.root()),
        );
        self.contributed_extensions.sort();
        self.contributed_extensions.dedup();
        self.contributed_config_extensions.sort();
        self.contributed_config_extensions.dedup();

        // Both halves of the index lower a file -- the skeleton for a closed one, the open set for
        // a buffer -- and they have to agree, or opening a file withdraws the keys its declarations
        // claimed.
        // And the property defaults a stated-properties rule reads, which lowering keeps only when
        // told to -- derived from the rules just installed, so the two cannot name different ones.
        let returns = self.skeleton.returns();
        let kept: Vec<Box<str>> = returns
            .stated_property_rules()
            .iter()
            .flat_map(|rule| rule.typed.iter().chain(&rule.listed).cloned())
            .chain(
                returns
                    .declared_inputs()
                    .iter()
                    .map(|rule| rule.property.clone()),
            )
            .chain(
                returns
                    .written_schema()
                    .iter()
                    .map(|rule| rule.table_property.clone()),
            )
            .chain(
                returns
                    .named_arguments()
                    .iter()
                    .filter_map(|rule| rule.from_property.clone()),
            )
            .collect();
        let listing: Vec<Box<str>> = self
            .skeleton
            .returns()
            .stated_property_rules()
            .iter()
            .flat_map(|rule| rule.listed_by_attribute.iter().cloned())
            .collect();
        let mixing: Vec<Box<str>> = self.skeleton.returns().mixin_methods().to_vec();
        let constructing: Vec<Box<str>> = self.skeleton.returns().construction_methods().to_vec();
        let constructed: Vec<Box<str>> = self
            .skeleton
            .returns()
            .constructed_entries()
            .iter()
            .map(|(class, _)| class.clone())
            .collect();
        let keyed = phrost_index::KeyedAttributes::of(keyed_attributes)
            .entering(entered_arguments)
            .keeping_defaults_of(kept)
            .keeping_lists_of(listing)
            .mixing_in_returns_of(mixing)
            .keeping_constructions(constructing, constructed)
            .marking_properties_filled_by(filling)
            .reading_std_class_items(std_class_items);
        self.open.set_keyed_attributes(keyed.clone());
        self.skeleton.set_keyed_attributes(keyed);

        // After the frameworks, because a framework contributes autoload rules of its own -- Drupal
        // registers every module's namespace from a `.info.yml` and composer knows about none of
        // them. What the roots settle is whose scope a file's top level is; see
        // `ProjectSkeleton::file_scope_is_private`.
        self.skeleton
            .set_source_roots(self.autoload.namespace_roots());
        // The same directories with the prefix each stands for, which is what says whether a file
        // declares the namespace the autoloader will look for it under.
        let mut dependencies = self.dependency_paths.clone();
        dependencies.push(layout.vendor_dir().to_path_buf());
        self.skeleton.set_dependency_paths(dependencies);
        self.skeleton.set_namespace_rules(
            self.autoload
                .psr4_rules()
                .map(|(prefix, dir)| (prefix.into(), dir.clone()))
                .collect(),
        );

        // Applied last, so that what the project says overrides what a framework assumed -- and
        // only what it says: a setting no source names keeps the default rather than resetting it.
        // Read at the top of this function, because `framework` and `files` decide what is indexed
        // and so have to be in hand before the providers and before discovery; everything from here
        // down is about how a finding is *reported*, and this is the one place any of it is applied,
        // which is what keeps the checker and the editor reporting the same rules.
        if let Some(style) = config.format.style.as_deref().and_then(FormatStyle::named) {
            self.format_style = style;
        }
        self.apply_lint(config.lint);
        if let Some(project) = config.diagnostics.project {
            self.diagnose = match project {
                true => Diagnose::Project,
                false => Diagnose::OpenOnly,
            };
        }
        // After the providers, and installed through the same call they use, so a project's entry and
        // a framework's are the same kind of fact from here on. A framework names its own accessors;
        // a project that wraps them loses the completion and the near-miss report unless it says so,
        // and nothing in the seam may name a customer's class.
        // Which pages a template included by a computed name is included from, which only the
        // project can say.
        for context in config.twig.context.into_iter().flatten() {
            self.skeleton
                .returns_mut()
                .add_twig_context(&context.templates, &context.from);
        }
        // Which property of which classes holds a `<<<TWIG` template, and which holds its variables.
        for inline in config.twig.inline.into_iter().flatten() {
            self.skeleton.returns_mut().add_twig_inline(
                &inline.class,
                &inline.template,
                &inline.variables,
            );
        }
        for argument in config.catalog.argument.into_iter().flatten() {
            self.skeleton.returns_mut().bind_argument(
                &argument.class,
                &argument.method,
                argument.at,
                &argument.suffix,
                &argument.catalog,
            );
        }

        // The skeleton derives the short display path itself, from this.
        self.skeleton.set_root(layout.root());
        self.layout.insert(layout).root()
    }

    /// Reads `phrost.toml` again and, when only its `[lint]` changed, puts the new rules in force.
    ///
    /// A rule switched on or off is the edit a person makes over and over while tuning a project,
    /// and each one used to read the whole project again: on a 2 000-file project, seconds of work
    /// and a second index's worth of memory per save, to change which findings are shown. The
    /// index does not depend on `[lint]` at all -- only on which frameworks are on, which files are
    /// read, and what `[twig]` and `[catalog]` teach it -- so when everything else reads the same,
    /// the rules are replaced here and the caller only has to ask each file again.
    ///
    /// A file that no longer reads is `Everything`, as it was: the defaults stand in for it and
    /// the pass that applies them is the one that says why.
    pub fn reread_settings(&mut self) -> Reread {
        let (Some(root), Some(before)) = (
            self.layout
                .as_ref()
                .map(|layout| layout.root().to_path_buf()),
            self.settings_read.as_ref(),
        ) else {
            return Reread::Everything;
        };
        let (after, errors) =
            phrost_project::ProjectConfig::resolve(&root, self.editor_config.as_ref());
        if !errors.is_empty() {
            return Reread::Everything;
        }
        if &after == before {
            return Reread::Unchanged;
        }
        let beside_lint = |config: &phrost_project::ProjectConfig| phrost_project::ProjectConfig {
            lint: phrost_project::LintConfig::default(),
            ..config.clone()
        };
        if beside_lint(&after) != beside_lint(before) {
            return Reread::Everything;
        }
        self.lint = LintRules::default();
        self.apply_lint(after.lint.clone());
        self.settings_read = Some(after);
        Reread::Lint
    }

    /// Puts what a `[lint]` section says over the rules in force: a setting it does not name
    /// keeps what was there, which on both callers is the default.
    fn apply_lint(&mut self, lint: phrost_project::LintConfig) {
        if let Some(categories) = lint.categories {
            self.lint.categories = categories
                .iter()
                .filter_map(|name| phrost_syntax_features::lint::LintCategory::named(name))
                .collect();
        }
        if let Some(off) = lint.off {
            self.lint.off = off;
        }
        if let Some(on) = lint.on {
            self.lint.on = on;
        }
    }
}
