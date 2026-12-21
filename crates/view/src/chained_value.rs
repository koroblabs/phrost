//! What a statement being built around a written value has to know about it.
//!
//! `$this->orders.foreach` is typed before there is any statement, so the value is a chain read off
//! the text -- see [`ChainRoot`] -- and the questions are the ones the statement asks: can it be
//! walked, what does a pass of the loop hold, may it be null.

use phrost_body::OccurrenceKind;
use phrost_model::{BuiltinTy, Name, TextSize};

use crate::{
    chain::{ChainRoot, ChainStep},
    references::SentinelReach,
    resolve::HIERARCHY_DEPTH,
    view::IndexView,
};

/// The answers. Where the value's type is not known, each one is the answer that rules nothing out.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ChainedValue {
    /// The one class it is.
    pub class: Option<Name>,
    /// Whether a `foreach` can walk it. Only a type that certainly cannot be walked says no.
    pub walks: bool,
    /// The class of what one pass of the loop holds.
    pub element: Option<Name>,
    pub may_be_null: bool,
    /// Whether it is certainly something `throw` takes.
    pub throws: bool,
}

impl IndexView<'_> {
    /// What the value a written receiver chain ends at allows.
    pub fn chained_value(
        &self,
        offset: TextSize,
        root: ChainRoot<'_>,
        steps: &[ChainStep<'_>],
    ) -> ChainedValue {
        let unknown = ChainedValue {
            class: None,
            walks: true,
            element: None,
            may_be_null: true,
            throws: false,
        };
        let held = self.chain_held(offset, root, steps);
        let (Some(hir), [value]) = (self.current().map(|open| open.hir()), held.as_slice()) else {
            return unknown;
        };
        let classes = self.chain_classes(offset, root, steps);
        let element = self.element_of_held(offset, hir, value);
        ChainedValue {
            class: self.class_of_held(offset, hir, value),
            walks: element.is_some()
                || match self.kind_of_held(hir, value) {
                    None | Some(BuiltinTy::Mixed | BuiltinTy::Array | BuiltinTy::Iterable) => {
                        classes.is_empty()
                            || classes
                                .classes()
                                .iter()
                                .any(|class| !self.iterates_its_properties(class.as_str()))
                    }
                    Some(BuiltinTy::Object) => classes
                        .classes()
                        .iter()
                        .any(|class| !self.iterates_its_properties(class.as_str())),
                    Some(_) => false,
                },
            element: element.and_then(|element| self.class_of_held(offset, hir, &element)),
            may_be_null: self.null_reach_of(hir, value) != SentinelReach::Impossible,
            throws: !classes.is_empty()
                && classes
                    .classes()
                    .iter()
                    .all(|class| self.descends_from(class.as_str(), "Throwable", HIERARCHY_DEPTH)),
        }
    }

    /// Whether something after `offset` reads what the local holds there, so that binding the name
    /// again would hand it another value.
    ///
    /// By what comes next in the text: a write first means the old value was finished with, which
    /// is what two loops over `$orders as $order` in one function are.
    pub fn local_is_read_after(&self, offset: TextSize, name: &str) -> bool {
        self.local_occurrences(offset, name)
            .into_iter()
            .filter(|occurrence| occurrence.range.start() > offset)
            .min_by_key(|occurrence| occurrence.range.start())
            .is_some_and(|occurrence| occurrence.kind == OccurrenceKind::Read)
    }
}
