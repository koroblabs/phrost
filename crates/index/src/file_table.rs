//! The skeleton's files, by id.
//!
//! A vector indexed by the id rather than a hash map, because ids are dense: the file system
//! numbers files in the order it meets them, from zero. A map kept every entry -- a few hundred bytes
//! each -- in its slots, and a map doubles its slots past seven eighths full: 29 016 files on a
//! Drupal checkout sat just past 28 672, so 65 536 slots held them, half empty, and the table was a
//! sixth of the index. Here a file that is removed leaves its slot empty, and a slot costs what an
//! entry does.

use phrost_model::FileId;

use crate::skeleton::FileSkeleton;

#[derive(Debug, Default)]
pub(crate) struct FileTable {
    slots: Vec<Option<(FileId, FileSkeleton)>>,
    len: usize,
}

impl FileTable {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            slots: Vec::with_capacity(capacity),
            len: 0,
        }
    }

    fn index(file: FileId) -> usize {
        file.as_raw() as usize
    }

    pub(crate) fn get(&self, file: &FileId) -> Option<&FileSkeleton> {
        self.slots
            .get(Self::index(*file))?
            .as_ref()
            .map(|(_, entry)| entry)
    }

    pub(crate) fn get_mut(&mut self, file: &FileId) -> Option<&mut FileSkeleton> {
        self.slots
            .get_mut(Self::index(*file))?
            .as_mut()
            .map(|(_, entry)| entry)
    }

    pub(crate) fn insert(&mut self, file: FileId, entry: FileSkeleton) -> Option<FileSkeleton> {
        let at = Self::index(file);
        if at >= self.slots.len() {
            self.slots.resize_with(at + 1, || None);
        }
        let previous = self.slots[at].replace((file, entry)).map(|(_, old)| old);
        if previous.is_none() {
            self.len += 1;
        }
        previous
    }

    pub(crate) fn remove(&mut self, file: &FileId) -> Option<FileSkeleton> {
        let removed = self
            .slots
            .get_mut(Self::index(*file))?
            .take()
            .map(|(_, entry)| entry);
        if removed.is_some() {
            self.len -= 1;
        }
        removed
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&FileId, &FileSkeleton)> {
        self.slots
            .iter()
            .filter_map(|slot| slot.as_ref().map(|(file, entry)| (file, entry)))
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &FileId> {
        self.iter().map(|(file, _)| file)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &FileSkeleton> {
        self.iter().map(|(_, entry)| entry)
    }

    /// The bytes the slots take, entries included: an entry is stored in its slot.
    pub(crate) fn heap_size(&self) -> usize {
        self.slots.capacity() * std::mem::size_of::<Option<(FileId, FileSkeleton)>>()
    }
}

impl<'t> IntoIterator for &'t FileTable {
    type Item = (&'t FileId, &'t FileSkeleton);
    type IntoIter = Box<dyn Iterator<Item = Self::Item> + 't>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}
