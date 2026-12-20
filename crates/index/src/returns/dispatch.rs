//! Methods that dispatch on a catalog key: the rule a method declares, and the keys each file
//! claims for it.

use super::*;

impl ReturnContracts {
    /// Records that a call to `method` declares an extension point by one of its arguments.
    ///
    /// The rule arrives whole rather than as six parameters, and that is not tidiness: four of them
    /// are strings, two of those are a prefix and a suffix around the same name, and a call site
    /// that swapped them would compile and fill a catalog no reader can index into.
    pub fn add_dispatcher(&mut self, method: &str, rule: DispatchRule) {
        let rules = entry(&mut self.dispatchers, method);
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }

    /// The dispatch rules for `method`, empty when no framework named it.
    pub fn dispatch_rules(&self, method: &str) -> &[DispatchRule] {
        find(&self.dispatchers, method).map_or(&[], Vec::as_slice)
    }

    /// Whether any framework named a dispatching method at all.
    ///
    /// The gate that keeps ingest from walking a file's call sites when nothing would read one,
    /// which is every project with no framework detected -- and the reason indexing a project that
    /// dispatches nothing costs one emptiness check per file.
    pub fn names_any_dispatcher(&self) -> bool {
        !self.dispatchers.is_empty()
    }

    /// Records that a call declares `key` of `catalog`.
    pub fn claim_dispatch(&mut self, catalog: &str, key: &str, call: Dispatch) {
        let calls = self
            .dispatched
            .entry(catalog.into())
            .or_default()
            .entry(key.into())
            .or_default();
        if !calls.contains(&call) {
            calls.push(call);
        }
    }

    /// Withdraws every dispatch a file made of one key, and the key with it when nothing else
    /// dispatches it.
    pub fn withdraw_dispatch(&mut self, file: FileId, catalog: &str, key: &str) {
        let Some(keys) = self.dispatched.get_mut(catalog) else {
            return;
        };
        let Some(calls) = keys.get_mut(key) else {
            return;
        };
        calls.retain(|call| call.file != file);
        if calls.is_empty() {
            keys.remove(key);
        }
    }

    /// Every call that dispatches `key`, in the order they were claimed.
    ///
    /// Ungated: whether a call really is a dispatch depends on what its receiver turns out to be,
    /// and that is a hierarchy question this crate cannot answer. A caller that reports on the
    /// answer must apply [`Dispatch::required`] first.
    pub fn dispatches(&self, catalog: &str, key: &str) -> &[Dispatch] {
        self.dispatched
            .get(catalog)
            .and_then(|keys| keys.get(key))
            .map_or(&[], Vec::as_slice)
    }

    /// Every dispatched key and the calls claiming it, in a stable order.
    ///
    /// For the index dump, which is what `incremental == from-scratch` compares -- a dispatch a
    /// re-ingested file failed to withdraw is invisible without it.
    pub fn dispatched_keys(&self) -> Vec<(&str, &str, Vec<&Dispatch>)> {
        let mut rows = self
            .dispatched
            .iter()
            .flat_map(|(catalog, keys)| {
                keys.iter().map(move |(key, calls)| {
                    let mut calls = calls.iter().collect::<Vec<_>>();
                    calls.sort_by_key(|call| (call.file, call.range.start()));
                    (&**catalog, &**key, calls)
                })
            })
            .collect::<Vec<_>>();
        rows.sort_by_key(|(catalog, key, _)| (*catalog, *key));
        rows
    }
}
