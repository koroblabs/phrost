//! The flattened member tables the skeleton keeps between requests, and the class lookup the
//! flattener reads through.

use super::*;

/// How many flattened member tables the skeleton keeps between requests -- see
/// [`ProjectSkeleton::remember_flattened`].
const FLATTENED_LIMIT: usize = 256;

/// Looks a class up by fully-qualified name, so flattening can walk a hierarchy across files.
impl ClassSource for ProjectSkeleton {
    fn class(&self, fqn: &str) -> Option<ClassFacts<'_>> {
        let declarers = self.class_declarers(fqn);
        // The best-ranked declarer, for the same reason every other lookup uses it: a name declared
        // twice has one answer, and it must not depend on discovery order.
        let winner = *self.rank(declarers).first()?;
        let file = self.files.get(&winner.file)?;
        let symbol = file.scope.symbols().get(winner.symbol as usize)?;
        let class = file.classes.iter().find(|class| class.fqn == symbol.fqn)?;

        Some(ClassFacts {
            fqn: &class.fqn,
            kind: class.kind,
            is_abstract: class.is_abstract,
            enum_backing: class.enum_backing,
            extends: &class.extends,
            implements: &class.implements,
            uses: &class.uses,
            adaptations: &class.adaptations,
            mixins: class.mixins(),
            implied_mixins: self.returns.implied_mixins_of(class.fqn.as_str()).0,
            opened: self.returns.opened_methods_of(class.fqn.as_str()),
            tagged_from: self.returns.tag_sources_of(class.fqn.as_str()),
            members: &class.members,
        })
    }
}

/// The memo the flattener reads and fills -- see the `flattened` field.
impl FlattenMemo for ProjectSkeleton {
    /// A class's flattened member table, if a request already built it and nothing it was built
    /// from has changed since. `key` is the folded name, as `IndexView::members` keys it.
    fn flattened(&self, key: &str) -> Option<Arc<MemberTable>> {
        let mut memo = self.lock_flattened();
        memo.tick += 1;
        let tick = memo.tick;
        let (table, used) = memo.tables.get_mut(key)?;
        *used = tick;
        Some(Arc::clone(table))
    }

    /// Keeps a table for the next request.
    ///
    /// Bounded, because a sweep over a whole project would otherwise hold a table for every class
    /// it met, and a Drupal entity's runs to hundreds of members. Past the limit the table asked
    /// for longest ago goes, not the whole memo: a sweep meets a new class in nearly every file and
    /// the base classes under all of them are what is worth keeping. An incomplete table is not
    /// kept at all -- it was cut short by a class the index did not have, and that class arriving
    /// later would not appear among the contributors, so nothing would evict the stale answer.
    fn remember_flattened(&self, key: Box<str>, table: &Arc<MemberTable>) {
        if table.is_incomplete() {
            return;
        }
        let mut memo = self.lock_flattened();
        if memo.tables.len() >= FLATTENED_LIMIT {
            memo.forget_least_recent();
        }
        memo.tick += 1;
        let tick = memo.tick;
        memo.tables.insert(key, (Arc::clone(table), tick));
    }
}

/// The flattened member tables kept between requests, and a clock for telling which was asked
/// for least recently. See [`ProjectSkeleton::remember_flattened`].
#[derive(Debug, Default)]
pub(crate) struct FlattenedMemo {
    pub(crate) tables: FxHashMap<Box<str>, (Arc<MemberTable>, u64)>,
    tick: u64,
}

impl FlattenedMemo {
    /// Makes room by forgetting the quarter of the tables asked for longest ago.
    ///
    /// A quarter at once rather than one at a time, because finding the oldest is a pass over the
    /// whole memo: evicting one per insert made a sweep that meets a new class in nearly every file
    /// pay that pass on every table it built -- two of every hundred samples of a serial `check`
    /// over Symfony. One selection now pays for the next sixty-four inserts.
    fn forget_least_recent(&mut self) {
        let mut ticks: Vec<u64> = self.tables.values().map(|(_, used)| *used).collect();
        let cut = ticks.len() / 4;
        let (_, &mut oldest_kept, _) = ticks.select_nth_unstable(cut);
        self.tables.retain(|_, (_, used)| *used >= oldest_kept);
    }
}

impl ProjectSkeleton {
    /// Forgets every table built from any of these classes, because one of them just changed.
    pub(crate) fn forget_flattened_from(&self, changed: &[Name]) {
        if changed.is_empty() {
            return;
        }
        self.lock_flattened().tables.retain(|_, (table, _)| {
            !table.contributors().iter().any(|contributor| {
                changed
                    .iter()
                    .any(|name| name.as_str().eq_ignore_ascii_case(contributor.as_str()))
            })
        });
    }

    pub(crate) fn lock_flattened(&self) -> std::sync::MutexGuard<'_, FlattenedMemo> {
        // A request that panicked while holding this left a map of whole tables behind, not a
        // half-written one: every insert is one `Arc`. Poisoning would only turn a contained panic
        // into a second failure.
        self.flattened
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
