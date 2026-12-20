//! Where the skeleton's resident bytes went, by part.

use super::*;

/// Where a project's resident bytes went.
///
/// One field per thing worth defending separately, because the rule this measures is about *shape*
/// rather than total: the skeleton and the open buffers may be large, and the catalog and the type
/// table must not scale with `vendor/`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SkeletonMemory {
    /// Every interned string, once. The one place a name's bytes are counted.
    pub names: usize,
    /// The project-wide type table.
    pub types: usize,
    /// One absolute path per file, which reading a file needs.
    pub paths: usize,
    /// Namespaces, imports, and declared symbols, per file.
    pub scopes: usize,
    /// Class rows and their supertype lists.
    pub classes: usize,
    /// Member rows, which are the bulk of it on any real project.
    pub members: usize,
    /// Free function rows.
    pub functions: usize,
    /// The map from a name to the files that declare it, and the sorted short-name index.
    pub catalog: usize,
    /// The file table itself.
    pub files: usize,
    /// The words each of the project's own files holds, which a reference sweep reads instead of
    /// reading the project. Zero for a session that has indexed no user code.
    pub words: usize,
}

impl SkeletonMemory {
    pub fn total(&self) -> usize {
        self.names
            + self.types
            + self.paths
            + self.scopes
            + self.classes
            + self.members
            + self.functions
            + self.catalog
            + self.files
            + self.words
    }

    /// The rows a report prints, largest first.
    pub fn rows(&self) -> Vec<(&'static str, usize)> {
        let mut rows = vec![
            ("members", self.members),
            ("names", self.names),
            ("catalog", self.catalog),
            ("scopes", self.scopes),
            ("classes", self.classes),
            ("types", self.types),
            ("paths", self.paths),
            ("functions", self.functions),
            ("file table", self.files),
            ("words", self.words),
        ];
        rows.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
        rows
    }
}

impl ProjectSkeleton {
    /// Where this index's heap went, by part.
    ///
    /// Walks everything rather than keeping a running total: it is asked once, by a person, and a
    /// counter maintained on every ingest is a second source of truth that can disagree with the
    /// first.
    pub fn memory(&self) -> SkeletonMemory {
        use lspkit_memsize::MemSize;

        let mut found = SkeletonMemory {
            names: self.interner.heap_size(),
            types: self.types.heap_size(),
            // The dispatch table with it: it is catalog data, and on a real project it is a few
            // hundred bytes -- a row of its own would be a line of the report that never moves.
            catalog: self.owners.heap_size()
                + lspkit_memsize::table::<FileId, Box<[crate::RenderSite]>>(self.renders.len())
                + lspkit_memsize::table::<FileId, Box<[crate::ConfiguredThis]>>(
                    self.configured_this.len(),
                )
                + lspkit_memsize::table::<FileId, Box<[DispatchRow]>>(self.dispatches.len())
                + self
                    .dispatches
                    .values()
                    .map(|rows| lspkit_memsize::deep(rows))
                    .sum::<usize>()
                + lspkit_memsize::table::<FileId, crate::schema::FileSchema>(self.schemas.len())
                + self.schemas.values().map(MemSize::heap_size).sum::<usize>()
                + self
                    .class_defaults
                    .values()
                    .map(|kept| lspkit_memsize::deep(kept))
                    .sum::<usize>()
                + self
                    .constructions
                    .values()
                    .map(|kept| lspkit_memsize::deep(kept))
                    .sum::<usize>()
                + self
                    .macros
                    .values()
                    .map(|kept| lspkit_memsize::deep(kept))
                    .sum::<usize>()
                + lspkit_memsize::table::<u64, Vec<FileId>>(self.trait_users.len())
                + self
                    .trait_users
                    .values()
                    .map(|files| files.capacity() * std::mem::size_of::<FileId>())
                    .sum::<usize>(),
            files: self.files.heap_size(),
            ..SkeletonMemory::default()
        };

        for file in self.files.values() {
            // The path is an `Arc<Path>`, and the file table is the only holder, so its bytes belong
            // here.
            found.paths += file.path.as_os_str().len();
            found.scopes += file.scope.heap_size();
            found.words += file.words.as_ref().map_or(0, MemSize::heap_size);
            found.classes += lspkit_memsize::vec_flat(&file.classes);
            found.functions += lspkit_memsize::vec_flat(&file.functions);
            // Beside the functions: the other free declaration with a stored signature. A row is
            // flat but for the rare value built from other constants.
            found.functions += lspkit_memsize::deep(&file.constants);
            // With the members, because that is what a `@throws` is a fact about and because the
            // table is sparse enough that a row of its own would never move: 9 500 declarations of
            // a quarter of a million on a real project.
            found.members += lspkit_memsize::deep(&file.throws);
            found.members += lspkit_memsize::deep(&file.returned_paths);
            // With the catalog rather than in a row of its own: it is catalog data that happens to
            // be stored per file, and a row for what a real project measures at a few hundred bytes
            // would be a line of the report that never says anything.

            for class in &file.classes {
                found.classes += lspkit_memsize::vec_flat(&class.extends)
                    + lspkit_memsize::vec_flat(&class.implements)
                    + lspkit_memsize::vec_flat(&class.uses)
                    + lspkit_memsize::vec_flat(&class.adaptations)
                    + lspkit_memsize::vec_flat(&class.templates);
                found.members += lspkit_memsize::vec(&class.members);
            }
        }

        found
    }
}
