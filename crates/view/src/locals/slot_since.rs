//! What a slot of a local holds once the writes into that very slot since its binding are counted.
//!
//! A declared element answers for every slot of a container, and a write into one of them changes
//! that slot alone: `$now = explode(' ', microtime());` is a `list<string>`, and `$now[1] +=
//! substr(...)` makes its second slot a number. The declaration was asked first and alone, so the
//! write was never seen -- Symfony's Redis transport then read `is_float($now[1])` as always false.
//! A literal-built array already folds its writes in (see `filled`); this is the same writes read
//! for a container whose contents were declared somewhere else, and only for the slot asked about,
//! because the rest of the container is still what the declaration said.

use phrost_body::{ElementKey, FilledSlot, PathRoot, PathStep, ValuePath};
use phrost_hir::FileHir;
use phrost_model::TextSize;

use crate::{resolve::Held, view::IndexView};

impl IndexView<'_> {
    /// `declared`, the element the container's declaration gives the slot `path`'s first step
    /// reaches, with the writes into that slot since the container was bound applied in order.
    ///
    /// `None` where one of them wrote something this cannot name: the slot may hold a value of
    /// unknown type, and handing back the declaration would be the confident answer the code does
    /// not give. A computed key may be this one and joins what it wrote; an `unset` leaves what the
    /// slot held, which is what a read of a missing key is judged against anyway.
    pub(super) fn written_since_binding(
        &self,
        offset: TextSize,
        hir: &FileHir,
        path: &ValuePath,
        container: &Held,
        declared: Held,
        budget: u8,
    ) -> Option<Held> {
        let (PathRoot::Local(name), Some(PathStep::Element(Some(ElementKey::Literal(key))))) =
            (&path.root, path.steps.first())
        else {
            return Some(declared);
        };
        // Not on an object: a subscript there is `offsetGet`, and what `offsetSet` was handed is not
        // what it gives back -- Symfony's `$form['foo'] = 'bar'` sets a field's value, and
        // `$form['foo']` is still the field. A `mixed` that a slot was written into is an array by
        // then, or the write would have failed.
        if self.kind_of_held(hir, container) == Some(phrost_model::BuiltinTy::Object) {
            return Some(declared);
        }
        // The common case, a subscript nobody wrote by this key, pays a lookup in the body's index
        // of writes by root and nothing else; the binding and the reach of each write are asked
        // only where the slot was written.
        if !phrost_body::slot_written_in_scope(hir, offset, name.as_str(), key.as_str()) {
            return Some(declared);
        }
        let never = |hir: &FileHir, expr| self.call_never_returns(offset, hir, expr);
        // Since the binding, and from the top of the scope for a name nothing here binds -- a
        // parameter, a superglobal.
        let since =
            phrost_body::local_binding(hir, offset, name.as_str(), &never, &self.asserting())
                .and_then(|bound| bound.written_at);
        let fills = phrost_body::slots_filled_in_scope(hir, offset, name.as_str(), since, &never);
        let budget = budget.checked_sub(1)?;
        let join = |held: Held, value: Held| {
            self.union_of(offset, hir, vec![held, value], phrost_body::Unless::Nothing)
        };
        let mut held = declared;
        for fill in &fills {
            let value = || {
                fill.value
                    .as_ref()
                    .and_then(|value| self.resolve_path(fill.at, hir, value, budget))
            };
            held = match &fill.slot {
                // This slot: what went in, or beside what was there where the write may not have
                // run.
                FilledSlot::Named(written) if written == key => match (value()?, fill.certain) {
                    (value, true) => value,
                    (value, false) => join(held, value)?,
                },
                // A key nothing here can name may be this one, so what it wrote is one more thing
                // the slot may hold.
                FilledSlot::Computed(_) => join(held, value()?)?,
                // A write through this slot, or through one that may be it, leaves an array there.
                FilledSlot::Through(None) => {
                    join(held, Held::Builtin(phrost_model::BuiltinTy::Array))?
                }
                FilledSlot::Through(Some(written)) if written == key => {
                    Held::Builtin(phrost_model::BuiltinTy::Array)
                }
                _ => held,
            };
        }
        Some(held)
    }
}
