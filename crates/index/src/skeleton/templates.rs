//! Template languages read as the PHP they hold: the dialect a file's name selects, what its
//! templates are called, and the variables every template has.

use super::*;

/// What turns a template into PHP of the same length, and how many constructs it could not write
/// in place.
pub type TemplateToPhp = fn(&str) -> (String, usize);

/// A template language read as the PHP it holds. The framework seam's `TemplateDialect`, restated
/// below it for the reason the contracts are.
#[derive(Clone, Debug)]
pub struct TemplateDialect {
    pub suffix: Box<str>,
    pub to_php: TemplateToPhp,
    /// Where templates a call names live, from the project root.
    pub directory: Box<str>,
    /// What a template's name writes between directories.
    pub separator: Box<str>,
    /// Variables every template has, and the class each holds.
    pub shared: SharedVariables,
    /// The prefix the template a component tag names has, and the variables every such template
    /// has besides.
    pub components: Box<[(Box<str>, SharedVariables)]>,
    /// The functions `to_php` writes calls to that no file declares: a component tag's, an
    /// include's.
    pub calls: Box<[Box<str>]>,
    pub problems: TemplateProblems,
}

/// What in a template's structure its PHP cannot carry, and where, in bytes of the template.
pub(crate) type TemplateProblems = fn(&str) -> Vec<(std::ops::Range<usize>, String)>;

/// Variables a template has whatever renders it, and the class each holds.
pub(crate) type SharedVariables = Box<[(Box<str>, Box<str>)]>;

/// The dialect whose file-name ending `path` has.
pub(crate) fn template_dialect(dialects: &[TemplateDialect], path: &Path) -> Option<TemplateToPhp> {
    if dialects.is_empty() {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    dialects
        .iter()
        .find(|dialect| name.len() > dialect.suffix.len() && name.ends_with(&*dialect.suffix))
        .map(|dialect| dialect.to_php)
}

impl ProjectSkeleton {
    /// Records where the project's configuration names a class.
    ///
    /// Set rather than added to, like the namespace rules: the whole set is derived from one pass
    /// over the configuration, so a second pass replaces it and a stale half cannot survive.
    pub fn set_template_words(&mut self, words: std::collections::HashSet<Box<str>>) {
        self.template_words = words;
    }

    /// Whether a template writes this name, under any of the spellings Twig reaches it by.
    ///
    /// Lowercased on both sides, because PHP looks a method up that way and a template writes
    /// whatever casing the author typed.
    pub fn a_template_writes(&self, name: &str) -> bool {
        self.template_words
            .contains(name.to_ascii_lowercase().as_str())
    }

    /// Records the names one template renders other templates by, replacing what it said before.
    pub fn set_twig_includes(&mut self, template: &Path, names: Vec<Box<str>>) {
        self.twig_includes
            .retain(|(including, _)| &**including != template);
        let template: std::sync::Arc<Path> = template.into();
        self.twig_includes.extend(
            names
                .into_iter()
                .map(|name| (std::sync::Arc::clone(&template), name)),
        );
    }

    /// The file a template name loads, by the catalogs a Twig loader named: its names, then its
    /// aliases.
    pub fn twig_path_of(&self, name: &str) -> Option<&Path> {
        let returns = self.returns();
        returns.twig_loaders().iter().find_map(|loader| {
            returns
                .catalog_placed_at(&loader.templates, name)
                .or_else(|| returns.catalog_placed_at(&loader.aliases, name))
                .map(|place| &*place.path)
        })
    }

    /// Every template of the project's own that renders the one at `path` by a name it writes,
    /// each once.
    pub fn twig_includers_of(&self, path: &Path) -> Vec<&Path> {
        let mut found: Vec<&Path> = Vec::new();
        for (including, name) in &self.twig_includes {
            if &**including != path
                && self.twig_path_of(name) == Some(path)
                && !found.contains(&&**including)
            {
                found.push(including);
            }
        }
        found
    }

    /// Records that a file whose name ends in `suffix` is a template, read as what `to_php` makes
    /// of it.
    pub fn add_template_dialect(&mut self, dialect: TemplateDialect) {
        self.template_dialects
            .retain(|known| !known.suffix.eq_ignore_ascii_case(&dialect.suffix));
        self.template_dialects.push(dialect);
    }

    /// The name a call renders `path` by: Laravel's `posts.show` for
    /// `resources/views/posts/show.blade.php`.
    pub fn template_name(&self, path: &Path) -> Option<String> {
        let name = path.file_name()?.to_str()?;
        let dialect = self.template_dialects.iter().find(|dialect| {
            name.len() > dialect.suffix.len() && name.ends_with(&*dialect.suffix)
        })?;
        let within = path
            .strip_prefix(self.root.as_ref()?)
            .ok()?
            .strip_prefix(&*dialect.directory)
            .ok()?
            .to_str()?;
        let within = within.strip_suffix(&*dialect.suffix)?;
        Some(
            within
                .split(std::path::MAIN_SEPARATOR)
                .collect::<Vec<_>>()
                .join(&dialect.separator),
        )
    }

    /// Whether the dialect reading the template at `path` writes calls to `function`, which no file
    /// declares.
    pub fn template_writes(&self, path: &Path, function: &str) -> bool {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        self.template_dialects
            .iter()
            .find(|dialect| name.len() > dialect.suffix.len() && name.ends_with(&*dialect.suffix))
            .is_some_and(|dialect| {
                dialect
                    .calls
                    .iter()
                    .any(|call| call.eq_ignore_ascii_case(function))
            })
    }

    /// What in the structure of the template at `path`, whose text is `text`, its PHP cannot carry.
    /// Nothing for a file that is no template.
    pub fn template_problems(
        &self,
        path: &Path,
        text: &str,
    ) -> Vec<(std::ops::Range<usize>, String)> {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return Vec::new();
        };
        self.template_dialects
            .iter()
            .find(|dialect| name.len() > dialect.suffix.len() && name.ends_with(&*dialect.suffix))
            .map_or_else(Vec::new, |dialect| (dialect.problems)(text))
    }

    /// What the name of the template at `path` writes between directories.
    pub fn template_separator(&self, path: &Path) -> Option<&str> {
        let name = path.file_name()?.to_str()?;
        self.template_dialects
            .iter()
            .find(|dialect| name.len() > dialect.suffix.len() && name.ends_with(&*dialect.suffix))
            .map(|dialect| &*dialect.separator)
    }

    /// Whether `path` is a template some framework reads as PHP.
    pub fn is_template(&self, path: &Path) -> bool {
        self.template_dialect(path).is_some()
    }

    /// The text `path` is read as: itself, or for a template the PHP its dialect makes of it.
    ///
    /// Every place a file's text enters the index goes through here -- a read from disk, a batch,
    /// an open buffer -- because a template read as markup in one place and as PHP in another is
    /// a file the open and closed tiers describe differently. The PHP is as long as the template
    /// and keeps its newlines, so a position means the same thing in both and nothing translates
    /// one.
    pub fn as_php(&self, path: &Path, text: &str) -> Option<String> {
        let to_php = self.template_dialect(path)?;
        Some(to_php(text).0)
    }

    fn template_dialect(&self, path: &Path) -> Option<TemplateToPhp> {
        template_dialect(&self.template_dialects, path)
    }

    /// The variables every template at `path` has.
    pub fn template_shared_names(&self, path: &Path) -> Vec<&str> {
        self.shared_for(path).map(|(name, _)| name).collect()
    }

    /// The class a variable every template at `path` has holds, when one does.
    pub fn template_shared(&self, path: &Path, name: &str) -> Option<&str> {
        self.shared_for(path)
            .find(|(variable, _)| *variable == name)
            .map(|(_, class)| class)
    }

    /// What every template at `path` has, and -- for a component's -- what every component has.
    fn shared_for(&self, path: &Path) -> impl Iterator<Item = (&str, &str)> {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        let dialect = self.template_dialects.iter().find(|dialect| {
            file_name.len() > dialect.suffix.len() && file_name.ends_with(&*dialect.suffix)
        });
        let name = self.template_name(path);
        dialect
            .into_iter()
            .flat_map(move |dialect| {
                let own = dialect
                    .components
                    .iter()
                    .find(|(prefix, _)| {
                        name.as_deref()
                            .is_some_and(|name| name.starts_with(&**prefix))
                    })
                    .map_or(&[][..], |(_, shared)| &shared[..]);
                dialect.shared.iter().chain(own)
            })
            .map(|(name, class)| (&**name, &**class))
    }

    /// The dialects, for a batch that reads files away from the skeleton.
    pub(crate) fn template_dialects(&self) -> Vec<TemplateDialect> {
        self.template_dialects.clone()
    }
}
