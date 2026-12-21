//! Reading PHP declarations out of a `.phar` archive.
//!
//! A tool can ship as one archive and nothing else: `phpstan/phpstan` installs `phpstan.phar` and a
//! `bootstrap.php` whose autoloader loads `PHPStan\` classes out of it, and there is no directory
//! anywhere in the checkout that declares `PHPStan\Type\Type`. A project that writes a PHPStan
//! extension then reads as a file of undefined types, and the only way out was excluding the
//! directory.
//!
//! # Why the files are written out rather than read in place
//!
//! For the reason the standard library is ([`phrost_stubs`]): a docblock is read on demand from a
//! range in a file, and goto has to open something an editor can open. A path inside an archive is
//! neither. So the wanted entries are extracted once into a cache directory and walked from there
//! as a dependency, like any other vendored code.
//!
//! # Why the directory is keyed by the archive's size and time
//!
//! Hashing 32 MB at every start to learn that nothing changed is the work `StubSet` refuses for the
//! same reason. A `composer update` rewrites the archive, which changes both, and a new directory
//! is written beside the old one.
//!
//! # Why an old version stays a day
//!
//! Because something may still be reading it. A server that started before the update indexed the
//! old directory and reads docblocks out of it on every hover until it reads the project again, and
//! the editor and `phrost check` share the cache -- so a `check` run on the updated checkout must
//! not take those files from under the editor. Each start that uses a directory marks it used, and
//! a version goes once nothing has started on it for [`KEPT_UNUSED`]: a project leaves its current
//! extraction behind and not one per version it ever had. A half-written directory a process
//! abandoned goes by the same rule, and one being written now is new by definition.
//!
//! # The format
//!
//! A stub of PHP ending in `__HALT_COMPILER();`, then a manifest of the entries, then their
//! contents back to back, then an optional signature. Only what extraction needs is read; an
//! entry stored compressed is reported and skipped rather than inflated, since no archive this
//! exists for compresses (PHPStan's does not) and a decompressor is a dependency for nothing.

use std::{
    fs, io,
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime},
};

#[cfg(test)]
mod tests;

/// How long a version of an extraction nothing has started on is kept. See the module's notes.
const KEPT_UNUSED: Duration = Duration::from_secs(24 * 60 * 60);

/// What ends the stub. Everything after it is the archive.
const HALT: &[u8] = b"__HALT_COMPILER();";

/// The entry flags that say its contents are compressed (zlib, bzip2).
const COMPRESSED: u32 = 0x0000_1000 | 0x0000_2000;

/// One file in an archive, as its manifest describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PharEntry {
    /// Relative to the archive's root, with `/` separators: `src/Type/Type.php`.
    pub name: String,
    /// Where its contents start in the archive's bytes, and how many there are as stored.
    offset: usize,
    stored: usize,
    compressed: bool,
}

/// An archive read whole, with its manifest parsed.
pub struct PharArchive {
    bytes: Vec<u8>,
    entries: Vec<PharEntry>,
}

/// The entries, not the bytes: an archive is tens of megabytes.
impl std::fmt::Debug for PharArchive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PharArchive")
            .field("entries", &self.entries.len())
            .finish()
    }
}

impl PharArchive {
    pub fn read(path: &Path) -> io::Result<Self> {
        Self::parse(fs::read(path)?)
    }

    pub fn parse(bytes: Vec<u8>) -> io::Result<Self> {
        let entries = Manifest::of(&bytes)?;
        Ok(Self { bytes, entries })
    }

    pub fn entries(&self) -> &[PharEntry] {
        &self.entries
    }

    /// An entry's contents, or `None` for one stored compressed.
    pub fn contents(&self, entry: &PharEntry) -> Option<&[u8]> {
        match entry.compressed {
            true => None,
            false => self.bytes.get(entry.offset..entry.offset + entry.stored),
        }
    }

    /// Writes the PHP files under the `wanted` directories into a directory of `cache` that
    /// belongs to this archive at its current size and time, and returns it.
    ///
    /// Reused as it stands when it is already there: a directory is renamed into place only once
    /// every file in it was written, so finding one means it is whole. Two servers extracting the
    /// same archive at once each write their own and the second rename loses harmlessly. Either
    /// way, the versions nothing has used for a day are removed.
    pub fn extract(archive: &Path, wanted: &[&str], cache: &Path) -> io::Result<Extracted> {
        // The one `NotFound` that means the archive is not installed. Every later failure is about
        // writing, and is said as one, so a caller can tell "nothing to read" from "could not".
        let metadata = fs::metadata(archive)?;
        Self::extract_present(archive, metadata, wanted, cache).map_err(|error| {
            io::Error::other(format!("extracting into {}: {error}", cache.display()))
        })
    }

    fn extract_present(
        archive: &Path,
        metadata: fs::Metadata,
        wanted: &[&str],
        cache: &Path,
    ) -> io::Result<Extracted> {
        let modified = metadata
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_nanos())
            .unwrap_or_default();
        let named = Self::key(&[archive.as_os_str().as_encoded_bytes()]);
        let version = Self::key(&[
            &metadata.len().to_le_bytes(),
            &modified.to_le_bytes(),
            wanted.join("\n").as_bytes(),
        ]);
        let directory = cache.join(format!("{named}-{version}"));
        if directory.is_dir() {
            Self::mark_used(&directory);
            Self::prune(cache, &named, &directory);
            return Ok(Extracted {
                directory,
                skipped: Vec::new(),
            });
        }

        let read = Self::read(archive)?;
        let partial = cache.join(format!("{named}-{version}.partial-{}", std::process::id()));
        let _ = fs::remove_dir_all(&partial);
        let mut skipped = Vec::new();
        for entry in read.entries() {
            if !entry.name.ends_with(".php")
                || !wanted.iter().any(|dir| entry.name.starts_with(dir))
            {
                continue;
            }
            let (Some(contents), Some(relative)) = (read.contents(entry), Self::safe(&entry.name))
            else {
                skipped.push(entry.name.clone());
                continue;
            };
            let path = partial.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, contents)?;
        }
        fs::create_dir_all(&partial)?;
        match fs::rename(&partial, &directory) {
            Ok(()) => {}
            // Somebody else finished first, and what they wrote is the same.
            Err(_) if directory.is_dir() => {
                let _ = fs::remove_dir_all(&partial);
            }
            Err(error) => return Err(error),
        }
        Self::prune(cache, &named, &directory);
        Ok(Extracted { directory, skipped })
    }

    /// Says a start is reading this directory, by its modification time.
    ///
    /// Best effort: a directory whose time cannot be set is one [`Self::prune`] may take a day
    /// early, which costs a re-extraction and nothing else.
    fn mark_used(directory: &Path) {
        if let Ok(handle) = fs::File::open(directory) {
            let _ = handle.set_modified(SystemTime::now());
        }
    }

    /// Removes this archive's other directories that nothing has started on for [`KEPT_UNUSED`]:
    /// older versions, and half-written ones a process abandoned. Not `current`, whatever its age.
    fn prune(cache: &Path, named: &str, current: &Path) {
        let Ok(siblings) = fs::read_dir(cache) else {
            return;
        };
        let prefix = format!("{named}-");
        let now = SystemTime::now();
        for sibling in siblings.flatten() {
            let path = sibling.path();
            let unused_long_enough = sibling
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .is_some_and(|idle| idle > KEPT_UNUSED);
            if path != current
                && unused_long_enough
                && sibling
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with(&prefix))
            {
                let _ = fs::remove_dir_all(path);
            }
        }
    }

    fn key(parts: &[&[u8]]) -> String {
        let mut hasher = blake3::Hasher::new();
        for part in parts {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part);
        }
        hasher.finalize().to_hex()[..16].to_owned()
    }

    /// An entry's name as a path that stays inside the directory it is written to.
    ///
    /// An archive is somebody else's bytes, and a name like `../../.zshrc` is one it can hold.
    fn safe(name: &str) -> Option<PathBuf> {
        let path = Path::new(name);
        path.components()
            .all(|component| matches!(component, Component::Normal(_)))
            .then(|| path.to_path_buf())
    }
}

/// Where an archive's files were written, and the wanted ones that could not be.
#[derive(Debug)]
pub struct Extracted {
    pub directory: PathBuf,
    /// Stored compressed, or named so that writing it would leave the directory.
    pub skipped: Vec<String>,
}

/// A cursor over the manifest's little-endian fields.
struct Manifest<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Manifest<'a> {
    fn of(bytes: &'a [u8]) -> io::Result<Vec<PharEntry>> {
        let halt = bytes
            .windows(HALT.len())
            .position(|window| window == HALT)
            .ok_or_else(|| Self::broken("no __HALT_COMPILER(); ends a stub"))?;
        let mut at = halt + HALT.len();
        // ` ?>` and then a line ending may follow, as PHP itself reads it.
        if bytes
            .get(at..at + 3)
            .is_some_and(|close| (close[0] == b' ' || close[0] == b'\n') && &close[1..] == b"?>")
        {
            at += 3;
            if bytes.get(at..at + 2) == Some(b"\r\n") {
                at += 2;
            } else if bytes.get(at) == Some(&b'\n') {
                at += 1;
            }
        }

        let mut manifest = Self { bytes, at };
        let length = manifest.u32()? as usize;
        let contents_start = at + 4 + length;
        let count = manifest.u32()?;
        let _api = manifest.take(2)?;
        let _flags = manifest.u32()?;
        let alias = manifest.u32()? as usize;
        manifest.take(alias)?;
        let metadata = manifest.u32()? as usize;
        manifest.take(metadata)?;

        let mut entries = Vec::new();
        let mut offset = contents_start;
        for _ in 0..count {
            let name_length = manifest.u32()? as usize;
            let name = String::from_utf8_lossy(manifest.take(name_length)?).into_owned();
            let _size = manifest.u32()?;
            let _time = manifest.u32()?;
            let stored = manifest.u32()? as usize;
            let _crc = manifest.u32()?;
            let flags = manifest.u32()?;
            let metadata = manifest.u32()? as usize;
            manifest.take(metadata)?;
            if offset + stored > bytes.len() {
                return Err(Self::broken("an entry runs past the end of the archive"));
            }
            // A directory is listed with a trailing slash and holds nothing.
            if !name.ends_with('/') {
                entries.push(PharEntry {
                    name,
                    offset,
                    stored,
                    compressed: flags & COMPRESSED != 0,
                });
            }
            offset += stored;
        }
        Ok(entries)
    }

    fn take(&mut self, count: usize) -> io::Result<&'a [u8]> {
        let taken = self
            .bytes
            .get(self.at..self.at + count)
            .ok_or_else(|| Self::broken("the manifest ends early"))?;
        self.at += count;
        Ok(taken)
    }

    fn u32(&mut self) -> io::Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn broken(what: &str) -> io::Error {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("not a phar archive: {what}"),
        )
    }
}
