//! A callback handed what the call wrote for another of the callee's parameters.
//!
//! `tap($value, $callback)` documents `@param TValue $value` and `@param callable(TValue): mixed
//! $callback`: the callback is handed exactly what the call wrote for `$value`. The signature says so
//! in two places that only agree through the call, so neither reading of a callback parameter beside
//! this one can answer it -- the declared signature names a template nothing binds on its own, and
//! the container reading is about elements, which `$value` has none of. Laravel's
//! `BelongsToMany::paginate` hands the paginator to a `tap` closure that way, and every access on it
//! went unresolved. Lowering records the pairing as positions; see
//! [`phrost_hir::ParamData::callback_handed`].
//!
//! # Why the null is taken out
//!
//! Every function of this shape that is not `tap` calls the callback only when the value is there:
//! `optional($value, $callback)` skips a `null`, `transform($value, $callback)` skips whatever is not
//! `filled()`. A `?Row` handed through as written would make every access inside those callbacks a
//! possible null that the callee has already ruled out -- a finding on correct code. So the value
//! goes in without its `null`, which for `tap` alone is a claim stronger than the code makes, and
//! cannot report anything that is not there.

use super::calls::CalledDeclaration;
use crate::{resolve::Held, view::IndexView};

impl IndexView<'_> {
    /// What the callback's parameter at `parameter` is handed, when the callee's signature says it
    /// is what the call wrote for another of its parameters.
    pub(crate) fn callback_parameter_bound_by_argument(
        &self,
        hir: &phrost_hir::FileHir,
        declared: &CalledDeclaration,
        call: &phrost_body::PassedTo,
        parameter: usize,
        budget: u8,
    ) -> Option<Held> {
        let params = declared.params();
        let (position, binding) = params.get(declared.parameter(call)?)?.callback_handed?;
        if usize::from(position) != parameter {
            return None;
        }
        let facts = crate::symbols::CallFacts {
            offset: call.at,
            hir,
            literals: &[],
            call: call.source,
            budget,
            receiver: &[],
            written: None,
        };
        let value = facts.written_argument(params, u16::from(binding))?;
        let path = phrost_body::value_path_of(hir, value)?;
        let held = self.resolve_path(call.at, hir, &path, budget)?;
        self.without_null(held)
    }
}
