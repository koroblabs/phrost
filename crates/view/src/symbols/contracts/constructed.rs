//! What a `new` makes, where the constructor's own conditional `@return` decides it.

use super::*;

impl IndexView<'_> {
    /// What a constructor's own conditional `@return` says this `new` makes, where the call settles it.
    ///
    /// `new \RecursiveDirectoryIterator($dir, \FilesystemIterator::SKIP_DOTS)` yields `SplFileInfo`
    /// and the same call with `CURRENT_AS_PATHNAME` yields `string`, and nothing a parameter's type
    /// says can bind that: the template turns on the *value* of an `int`. A return on a constructor
    /// is the one place a declaration can say which instance which value makes, so the stub writes
    /// `@return ($flags is int-mask<...> ? FilesystemIterator<SplFileInfo> : ...)` and this reads
    /// it the way a method's conditional return is read for the call.
    ///
    /// Only the class's own constructor, and only a branch naming the class itself with arguments:
    /// a subclass inheriting it is a different class, which the branch does not name, and a branch
    /// the call leaves unsettled says no more than the template's bound already does.
    pub(crate) fn constructed_by_contract(
        &self,
        class: &Name,
        constructor: &phrost_sema::ResolvedMember,
        at: &CallFacts<'_>,
    ) -> Option<Held> {
        if !matches!(constructor.provenance, phrost_sema::MemberProvenance::Own) {
            return None;
        }
        let contract = constructor.row.contract.as_deref()?;
        let receiver = [Held::Class(class.clone())];
        let at = CallFacts {
            receiver: &receiver,
            ..*at
        };
        let Settled::One(phrost_sema::ReturnBranch::Ty(ty)) =
            self.settled_branch(&at, contract, &constructor.row.params, true)?
        else {
            return None;
        };
        let types = self.skeleton.types();
        let phrost_ty::TypeRef::Generic { base, args, .. } = types.get(ty) else {
            return None;
        };
        let phrost_ty::TypeRef::Named(named) = types.get(*base) else {
            return None;
        };
        if !named.as_str().eq_ignore_ascii_case(class.as_str()) {
            return None;
        }
        Some(Held::Applied {
            class: class.clone(),
            arguments: types
                .operands(*args)
                .iter()
                .map(|&ty| Held::Stored { ty, scope: None })
                .collect(),
        })
    }
}
