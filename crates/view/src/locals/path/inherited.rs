//! A parameter an override does not declare, read from the method it overrides.

use super::*;

impl IndexView<'_> {
    /// What the declaration this method overrides says about the parameter at `position`.
    ///
    /// The answer to [`PathRoot::InheritedParameter`]. An override with no type of its own and
    /// `{@inheritdoc}` above it is saying the parent's word is its own, and on a framework the
    /// parent is where every type is written: `preRender(&$values)` against
    /// `FieldPluginBase::preRender(ResultRow[] $values)` is 188 of the reference project's 202
    /// untyped parameters in one shape.
    ///
    /// By position and not by name, because that is how PHP matches a call to a signature and how
    /// an override is checked -- a parent free to name its parameter differently still speaks about
    /// the same slot.
    ///
    /// Strictly a lower bound, since PHP is contravariant on inputs and an override may accept
    /// more. What keeps that safe is where it is read: this answers what a *receiver* holds, which
    /// is the question an editor asks, and a declaration that widens writes a type rather than
    /// leaving the slot empty.
    pub(super) fn inherited_parameter(&self, offset: TextSize, position: u16) -> Option<Held> {
        let class = self.enclosing_class(offset)?;
        let method = self.enclosing_method(offset)?;
        // Climbing rather than one step, because the nearest declaration above usually has no type
        // either: Drupal's `FieldPluginBase::preRender(&$values)` carries `{@inheritdoc}` and the
        // `@param \Drupal\views\ResultRow[]` is on `FieldHandlerInterface`, two levels up. A
        // parent that says nothing is not an answer, it is the same question again.
        let mut above = class.clone();
        let mut owner = None;
        let mut ty = None;
        for _ in 0..crate::symbols::INHERIT_DEPTH {
            let Some((declarer, parent)) = self.overridden(above.as_str(), method.as_str()) else {
                break;
            };
            // With the docblock where it names subclasses of the hint, which is what the parent's
            // own body reads its parameter as.
            let found = parent.params.get(usize::from(position)).and_then(|row| {
                let chosen = row.effective_ty(self.skeleton.types())?;
                Some(self.documented_subclass(row.ty, row.doc_ty, chosen))
            });
            above = declarer.clone();
            if found.is_some() {
                owner = Some(declarer);
                ty = found;
                break;
            }
        }
        let (owner, ty) = (owner?, ty?);
        // `self` in the parent's `@param` means the class that wrote it, and `static` the one the
        // call was made on -- which here is the class doing the overriding.
        let scope = crate::resolve::RelativeScope {
            declaring: owner.clone(),
            called: class.clone(),
        };
        // And a template in it is the declarer's, filled in by whatever lies between the two.
        match self.declared_through(class.as_str(), owner.as_str(), ty, &[], &scope) {
            crate::symbols::Declared::Held(held) => Some(held),
            crate::symbols::Declared::Type { ty, nullable } => {
                let held = Held::Stored {
                    ty,
                    scope: Some(scope),
                };
                Some(match nullable {
                    true => Self::nullable(held),
                    false => held,
                })
            }
            crate::symbols::Declared::Unbound => None,
        }
    }

    /// The name of the method `offset` sits in, if it sits in one.
    ///
    /// The innermost by range, so a position inside a closure written in a method still answers
    /// with the method -- which is what every caller here wants, since a closure has no declaration
    /// of its own to override.
    pub(super) fn enclosing_method(&self, offset: TextSize) -> Option<Name> {
        let hir = self.current()?.hir();
        hir.classes()
            .flat_map(|(_, class)| hir.member_list(class.members))
            .map(|&id| hir.member(id))
            .filter(|member| member.full_range.contains_inclusive(offset))
            .min_by_key(|member| member.full_range.len())
            .map(|member| member.name.clone())
    }
}
