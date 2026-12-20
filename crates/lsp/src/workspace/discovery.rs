//! Finding the project's files, the words its templates and configuration write, and what the
//! project-wide sweep found reached.

use super::*;

impl Workspace {
    /// Every file worth reading, discovered without holding a lock on anything.
    ///
    /// Both kinds from one walk. A second walk for the configuration would cost what the first
    /// does -- the cost of a walk is `opendir` per directory and both want the same directories --
    /// so the extensions go in together and the results are told apart by name on the way out.
    pub fn discover(&self) -> Discovered {
        // Ordered by the lock rather than by this: a watched change is applied under the write
        // guard, so it lands either wholly before this read section or wholly after it.
        self.discovering.store(true, Ordering::Relaxed);
        self.layout
            .as_ref()
            .map(|layout| {
                let mut extensions = self.php_extensions().collect::<Vec<_>>();
                extensions.extend(CONFIG_EXTENSIONS);
                // In the walk that is already happening rather than a second one: a template is
                // found the way a configuration file is, and paying another pass over the tree at
                // every start for a fact one project-level check reads is what §3 refuses.
                extensions.extend(phrost_project::TEMPLATE_EXTENSIONS);
                // One list: both are paths to walk with ignore files off, and which of them a file
                // came from decides nothing -- the first pass has already said whose code it is.
                let mut paths = self.autoload.source_roots();
                paths.extend(self.framework_sources.iter().cloned());
                let mut found = Discovered::default();
                for file in
                    discover_php_files(layout, &extensions, &paths, &self.path_rules, &self.stubs)
                {
                    // The project's own only, for both of the two that are not PHP, which is the
                    // scope a reference sweep has: a dependency's configuration names a
                    // dependency's classes and a dependency's templates call its own methods, and
                    // neither is something anybody acts on from here.
                    if is_config_extension(&file.path) {
                        if file.origin == SourceOrigin::User {
                            found.configuration.push(file.path);
                        }
                    } else if is_template_extension(&file.path) {
                        if file.origin == SourceOrigin::User {
                            found.templates.push(file.path);
                        }
                    } else {
                        found.php.push((file.path, file.origin));
                    }
                }
                found
            })
            .unwrap_or_default()
    }

    /// Reads where the project's configuration names a class, and records it.
    ///
    /// Once per bootstrap, after the frameworks are installed -- the rules that say which key in
    /// which file names a class are theirs, and there is nothing to look for until they are in.
    /// Only the files some rule covers are opened, which is what makes it affordable: **53 of a
    /// real project's 1 551**, and the test for it is the file's name. Reading them all instead
    /// measured 54 ms of every start against 5.4 ms, for the same 441 sites.
    /// Every word the project's own templates write, for the dead-code pass.
    ///
    /// A Twig template calls a PHP method and no PHP file names it -- and often under another name
    /// again, since Twig reads `{{ node.title }}` as `$node->title`, `$node->title()`,
    /// `$node->getTitle()`, `$node->isTitle()` or `$node->hasTitle()`, whichever the object has. So
    /// the name a template writes is frequently not the name the method carries, and the getter
    /// spellings are recorded beside every word.
    ///
    /// Words rather than parsed calls, which is coarse and is the direction this has to be coarse
    /// in: the set is only ever consulted to *withhold* a finding, exactly as the member half of
    /// the dead-code rule already is. Twelve of the reference project's 124 unreached members are
    /// written in one, `{{ trade.status.getDescription }}` among them.
    ///
    /// Installed rather than cached, beside the configuration sites and for the same reason: it is
    /// read from files the index never holds, so there is nothing of it in a stored skeleton.
    pub fn install_template_words(&mut self, files: &[PathBuf]) {
        let mut words: std::collections::HashSet<Box<str>> = std::collections::HashSet::new();
        for path in files {
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            // And what each includes, from the same read: the one included finds who includes it
            // from these, to read the variables it is handed.
            self.skeleton
                .set_twig_includes(path, phrost_view::twig::included_template_names(&text));
            for word in text.split(|byte: char| !byte.is_ascii_alphanumeric() && byte != '_') {
                // Under three characters a word is `if`, `as` or a number, and no member name this
                // is asked about is that short either.
                if word.len() < 3 {
                    continue;
                }
                let word = word.to_ascii_lowercase();
                for prefix in ["get", "is", "has"] {
                    words.insert(format!("{prefix}{word}").into_boxed_str());
                }
                words.insert(word.into_boxed_str());
            }
        }
        self.skeleton.set_template_words(words);
    }

    pub fn install_config_sites(&mut self, files: &[PathBuf]) {
        let mut sites = Vec::new();
        for path in files {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            // Before the read, not after: a project's own configuration is over a thousand files
            // and a rule names a few dozen of them.
            if !self.project_view().covers_configuration(name) {
                continue;
            }
            // The buffer when the editor has one, because a file being edited is what the person
            // asking is looking at -- the same rule every other reader here follows.
            let text = match self.configs.get(path) {
                Some(held) => held.text.to_string(),
                None => match std::fs::read(path) {
                    // Lossy, for the reason a composer-generated file is read that way: a stray
                    // byte in a comment must not drop the file.
                    Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                    Err(_) => continue,
                },
            };
            let shared: Arc<Path> = Arc::from(path.as_path());
            sites.extend(
                self.project_view()
                    .config_class_sites(name, &text)
                    .into_iter()
                    .map(|site| phrost_index::ConfigSite {
                        path: Arc::clone(&shared),
                        name: site.name,
                        range: site.range,
                        member: site.member,
                    }),
            );
        }
        self.skeleton.set_config_sites(sites);
    }

    /// Every place the project's configuration names `fqn`.
    pub fn config_sites_naming(&self, fqn: &str) -> Vec<(PathBuf, phrost_model::TextRange)> {
        self.skeleton
            .config_sites_naming(fqn)
            .map(|site| (site.path.to_path_buf(), site.range))
            .collect()
    }

    /// Every class the project's configuration names, lowercased.
    ///
    /// For a reader asking what reaches a declaration rather than where: a service's `class:` is
    /// as good a reason for a class to exist as a `new` is.
    pub fn config_named_classes(&self) -> Vec<String> {
        self.skeleton
            .config_named_classes()
            .map(|name| name.to_ascii_lowercase())
            .collect()
    }

    /// Every member the project's configuration names, lowercased -- a route's `Class::action`.
    pub fn config_named_members(&self) -> Vec<String> {
        self.skeleton.config_named_members().collect()
    }

    /// Whether a class above this one also declares the member -- see `member_comes_from_above`.
    pub fn member_comes_from_above(
        &self,
        class_fqn: &str,
        kind: phrost_view::MemberKind,
        name: &str,
    ) -> bool {
        self.project_view()
            .member_comes_from_above(class_fqn, kind, name)
    }

    /// Whether composer calls this package an application rather than a library.
    pub fn is_an_application(&self) -> bool {
        self.is_an_application
    }

    /// Takes on what analysing one file found it reaches.
    ///
    /// Under a shared lock, because it is derived state -- see `phrost_index::Reached`. Called
    /// from both places a file is checked, which between them cover every file the project owns:
    /// the project-wide pass for the closed ones and the buffer check for the open ones.
    pub fn record_reached(&self, file: FileId, reaches: phrost_index::Reaches) {
        self.skeleton.record_reached(file, reaches);
    }

    /// Said once a pass has covered every file the project owns, which is what lets the unused
    /// check read an absence as an answer rather than as "not swept yet".
    pub fn mark_reached_complete(&self) -> bool {
        self.skeleton.mark_reached_complete()
    }

    /// Whether any check reads the record of what the project reaches.
    ///
    /// Asked before the pass that fills it is run a second time: gathering is free -- it rides on
    /// an analysis being done anyway -- and *judging again* is a whole pass, which is not worth
    /// paying for on a project that never switched the check on.
    /// Whether anything in the project reaches this member of this class -- see `Reached`.
    pub fn member_is_reached(&self, owner: &str, name: &str) -> bool {
        self.skeleton.member_is_reached(owner, name)
    }

    /// Whether something that is not a call written in PHP reaches this member.
    ///
    /// The one assembly of that rule -- see
    /// [`member_is_reached_without_a_call`](phrost_index::ProjectSkeleton::member_is_reached_without_a_call).
    pub fn member_is_reached_without_a_call(&self, owner: &str, name: &str) -> bool {
        self.skeleton.member_is_reached_without_a_call(owner, name)
    }

    /// Whether the project's configuration writes this member name anywhere.
    pub fn config_names_member(&self, name: &str) -> bool {
        self.skeleton.config_names_member(name)
    }

    pub fn reads_what_is_reached(&self) -> bool {
        self.lint.on.iter().any(|code| code == "unused-declaration")
    }

    /// Whether a framework finds this class by scanning rather than being told about it.
    pub fn is_discovered(&self, fqn: &str) -> bool {
        self.skeleton.is_discovered(fqn)
    }

    /// Every class a framework builds because of what it inherits, lowercased.
    pub fn discovered_by_inheritance(&self) -> std::collections::HashSet<String> {
        self.skeleton.discovered_by_inheritance()
    }

    /// Every place the project's configuration calls `class::member`.
    pub fn config_sites_calling(
        &self,
        class: &str,
        member: &str,
    ) -> Vec<(PathBuf, phrost_model::TextRange)> {
        self.skeleton
            .config_sites_calling(class, member)
            .map(|(site, at)| (site.path.to_path_buf(), at))
            .collect()
    }
}
