//! What the project's configuration and the editor's settings say: frameworks, lint and format
//! choices, the PHP floor, the autoload map.

use super::*;

impl Workspace {
    /// Why the standard library is missing, if it is.
    pub fn stub_error(&self) -> Option<&str> {
        self.stub_error.as_deref()
    }

    pub fn stub_count(&self) -> usize {
        self.stubs.len()
    }

    /// Every framework id phrost can detect or a project can name, whether or not it is in force.
    ///
    /// Here because this is the one module that asks the framework seam anything; the reference of
    /// lint rules needs it to say which integrations a rule can ever run under.
    pub fn known_frameworks() -> Vec<&'static str> {
        phrost_framework::known_ids()
    }

    /// Ids of the frameworks in force, for the startup log.
    pub fn frameworks(&self) -> &[&'static str] {
        &self.frameworks
    }

    /// How many paths the project and its frameworks take out of the walk, for the startup log.
    pub fn excluded_count(&self) -> usize {
        self.path_rules.excluded().len()
    }

    /// How many it takes back.
    pub fn included_count(&self) -> usize {
        self.path_rules.included().len()
    }

    /// The same, said the way a log should say it: which are on, and which the project asked for.
    ///
    /// Worth distinguishing because the two failures look identical from outside. A framework that
    /// was *not* detected explains a project whose services and hooks resolve to nothing; a
    /// framework that was only detected because the configuration named it explains one where a
    /// contract fires somewhere it should not. Neither is visible if the log says only the ids.
    pub fn framework_summary(&self) -> String {
        if self.frameworks.is_empty() {
            return "none detected".to_owned();
        }
        self.frameworks
            .iter()
            .map(
                |id| match self.configured_frameworks.iter().any(|named| named == id) {
                    true => format!("{id} (configured)"),
                    false => (*id).to_owned(),
                },
            )
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn layout(&self) -> Option<&ProjectLayout> {
        self.layout.as_ref()
    }

    /// The rules a reader is shown without asking for them.
    pub fn editor_lint(&self) -> phrost_syntax_features::lint::LintSelection<'_> {
        phrost_syntax_features::lint::LintSelection {
            categories: &self.lint.categories,
            off: &self.lint.off,
            on: &self.lint.on,
            framework_globals: &self.framework_globals,
        }
    }

    /// Globals the frameworks in force set on every request, for a lint run outside the editor.
    pub fn framework_globals(&self) -> &[&'static str] {
        &self.framework_globals
    }

    /// The checks a project asked for beyond the ones that always run.
    ///
    /// The same list the syntax rules read, because a person naming a rule in `phrost.toml` does not
    /// care which engine implements it.
    pub fn asked_for(&self) -> phrost_analysis::AskedFor<'_> {
        phrost_analysis::AskedFor {
            codes: &self.lint.on,
            off: &self.lint.off,
        }
    }

    /// The lint categories in force: what `phrost.toml` asked for, or
    /// [`LintCategory::UNASKED`](phrost_syntax_features::lint::LintCategory::UNASKED) where it
    /// names none.
    ///
    /// Read by the checker as well as by the editor. A command line that started from an empty list
    /// instead reported nothing from the syntax rules while the editor underlined their findings in
    /// the same file, which is the divergence
    /// [`Sweep::lint`](../../../phrost_cli/sweep/struct.Sweep.html) already warns about for the
    /// *named* rules -- the categories were the half still taken from somewhere else.
    pub fn lint_categories(&self) -> &[phrost_syntax_features::lint::LintCategory] {
        &self.lint.categories
    }

    /// The rules the project named, either way.
    ///
    /// For a caller that chooses the categories itself -- the checker takes them on the command line
    /// -- and must still honour what the project said: a rule switched off is off however the
    /// categories were chosen, or the checker reports what the editor does not.
    pub fn named_lint_rules(&self) -> (&[String], &[String]) {
        (&self.lint.off, &self.lint.on)
    }

    /// Why a configuration source was ignored, one reason per source that was not understood.
    ///
    /// A list rather than one message because there are two sources and either can be wrong on its
    /// own: a person told only about the first would fix it, restart, and find the second still there.
    pub fn config_errors(&self) -> &[String] {
        &self.config_errors
    }

    /// The house style a formatting request reprints in.
    pub fn format_style(&self) -> FormatStyle {
        self.format_style
    }

    /// What a format request reprints for: the style, and the oldest PHP the result has to run on.
    pub fn format_target(&self) -> phrost_syntax_features::format::FormatTarget {
        phrost_syntax_features::format::FormatTarget {
            style: self.format_style,
            php: self.php_floor,
        }
    }

    /// The oldest PHP the project says it runs on, for the syntax rules that are advice to write
    /// something a version added.
    pub fn php_floor(&self) -> Option<phrost_model::PhpVersion> {
        self.php_floor
    }

    pub fn autoload(&self) -> &AutoloadMap {
        &self.autoload
    }
}
