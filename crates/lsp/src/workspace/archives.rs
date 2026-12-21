//! Reading the classes a framework ships inside an archive rather than a directory.
//!
//! See `FrameworkProvider::phar_sources` for why, and `phrost_project::phar` for how: the wanted
//! directories are extracted once into a cache directory and walked from there as a dependency.

use std::path::Path;

use phrost_framework::PharSource;
use phrost_project::phar::PharArchive;

use super::Workspace;

impl Workspace {
    /// Extracts what `source` names and adds it to the code the project reads and does not own.
    ///
    /// Nothing when the archive is not there -- a provider detected by its package may find one
    /// installed without it -- or when this workspace writes no cache. A failure is said rather than
    /// swallowed, because its symptom is every class in the archive reading as undefined, which
    /// looks like a resolution bug.
    pub(super) fn read_archive(&mut self, root: &Path, source: &PharSource) {
        let archive = root.join(source.archive);
        let Some(cache) = self.archive_root.as_deref() else {
            return;
        };
        match PharArchive::extract(&archive, source.directories, cache) {
            Ok(extracted) => {
                if !extracted.skipped.is_empty() {
                    self.unread_archives.push(format!(
                        "{}: {} file(s) not read, stored compressed or under an unsafe name, \
                         first {}",
                        source.archive,
                        extracted.skipped.len(),
                        extracted.skipped[0]
                    ));
                }
                // Walked, which is what the sources are for, and not checked, which is what the
                // dependency paths are for: no autoload rule names a cache directory.
                self.framework_sources.push(extracted.directory.clone());
                self.dependency_paths.push(extracted.directory);
            }
            // A provider is detected by its package, and a package can be installed without the
            // archive: nothing to read, and nothing wrong with that.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => self
                .unread_archives
                .push(format!("{}: {error}", source.archive)),
        }
    }

    /// Why an archive a framework named was not read, or was read only in part.
    pub fn unread_archives(&self) -> &[String] {
        &self.unread_archives
    }
}
