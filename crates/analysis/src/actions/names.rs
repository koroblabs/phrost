//! Classes as the code around a place writes them, and the `use` lines that takes.

use phrost_model::{TextSize, short_name};
use phrost_view::{ImportEdit, ImportKind, IndexView, NameAnchor};

/// The class names one action writes, each imported once.
pub(super) struct ClassNames<'a, 'v> {
    view: &'a IndexView<'v>,
    at: TextSize,
    imports: Vec<(String, ImportEdit)>,
}

impl<'a, 'v> ClassNames<'a, 'v> {
    pub(super) fn at(view: &'a IndexView<'v>, at: TextSize) -> Self {
        Self {
            view,
            at,
            imports: Vec::new(),
        }
    }

    /// `fqn` by its short name where that means it or an import can make it, and whole otherwise.
    pub(super) fn written(&mut self, fqn: &str) -> String {
        let fqn = fqn.trim_start_matches('\\');
        let short = short_name(fqn);
        let means = self
            .view
            .resolve_name(self.at, short, NameAnchor::Relative, ImportKind::ClassLike)
            .is_some_and(|found| found.fqn.as_str().eq_ignore_ascii_case(fqn));
        if means || self.imports.iter().any(|(path, _)| path == fqn) {
            return short.to_owned();
        }
        // A class of no namespace is one character from being written whole, and a file that has a
        // `use` line for one is rare.
        if !fqn.contains('\\') {
            return format!("\\{fqn}");
        }
        // Two classes of one short name cannot both have it.
        let taken = self
            .imports
            .iter()
            .any(|(path, _)| short_name(path).eq_ignore_ascii_case(short));
        match self
            .view
            .import_for(self.at, fqn, ImportKind::ClassLike)
            .filter(|_| !taken)
        {
            Some(import) => {
                self.imports.push((fqn.to_owned(), import));
                short.to_owned()
            }
            None => format!("\\{fqn}"),
        }
    }

    pub(super) fn into_imports(self) -> impl Iterator<Item = ImportEdit> {
        self.imports.into_iter().map(|(_, import)| import)
    }
}
