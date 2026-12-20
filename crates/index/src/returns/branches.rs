//! Which declarations a returned value is settled for: a sentinel never produced, a union one
//! earlier call or a missing argument picks a branch of, a class an argument names, and the
//! docblocks written for somebody else.

use super::*;

impl ReturnContracts {
    /// Records that `class::method` never returns the `sentinel` its type admits.
    ///
    /// `only_when` is the state a real sentinel would come from, and `None` says there is no such
    /// state -- see [`Unproduced::only_when`].
    pub fn add_unproduced(
        &mut self,
        class: &str,
        method: &str,
        sentinel: BuiltinTy,
        only_when: Option<&str>,
        needs_argument: Option<u16>,
    ) {
        let declarers = entry(&mut self.unproduced, method);
        let row = Unproduced {
            class: class.into(),
            sentinel,
            only_when: only_when.map(Box::from),
            needs_argument,
        };
        if !declarers.contains(&row) {
            declarers.push(row);
        }
    }

    /// The classes declaring that `method` never produces `sentinel`, empty when none do.
    ///
    /// The caller decides whether the receiver is one of them or below one -- the hierarchy is the
    /// view's to walk, and this crate has no opinion about conformance.
    ///
    /// An iterator rather than a slice: one list holds every sentinel so that a rule about them has
    /// one place to live, and filtering it must not allocate on a path every member access walks.
    pub fn unproduced_declarers(
        &self,
        method: &str,
        sentinel: BuiltinTy,
    ) -> impl Iterator<Item = &str> {
        find(&self.unproduced, method)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .filter(move |row| row.sentinel == sentinel)
            .map(|row| row.class.as_ref())
    }

    /// The same list, with the state each hides a real sentinel in.
    ///
    /// Separate from [`Self::unproduced_declarers`] rather than replacing it, because the two are
    /// asked on different paths: that one runs on every member access and wants no second field to
    /// carry, and this one runs only when a project asks to be told what is being decided for it.
    pub fn disclosed_declarers(
        &self,
        method: &str,
        sentinel: BuiltinTy,
    ) -> impl Iterator<Item = (&str, &str, Option<u16>)> {
        find(&self.unproduced, method)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .filter(move |row| row.sentinel == sentinel)
            .filter_map(|row| {
                Some((
                    row.class.as_ref(),
                    row.only_when.as_deref()?,
                    row.needs_argument,
                ))
            })
    }

    /// Records that `class::method`'s declared union is settled by an earlier `after` on the same
    /// receiver.
    pub fn add_chained(
        &mut self,
        class: &str,
        method: &str,
        after: &str,
        then: phrost_model::BuiltinTy,
        otherwise: phrost_model::BuiltinTy,
    ) {
        entry(&mut self.chained, method).push(ChainedBranch {
            class: class.into(),
            after: after.into(),
            then,
            otherwise,
        });
    }

    /// The chain contracts for `method`, empty when none.
    ///
    /// Keyed by method name so the commonest answer -- there is no contract -- costs one scan of a
    /// handful of short strings. Which class the receiver is, and whether the switching call was
    /// made, are the caller's: the hierarchy and the chain are the view's to walk and this crate
    /// has no opinion about either.
    pub fn chained_branches(&self, method: &str) -> &[ChainedBranch] {
        find(&self.chained, method).map_or(&[], Vec::as_slice)
    }

    /// Records that `class::method`'s union of a collection and its element is settled by an
    /// earlier call -- see [`ChainedOperandRule`].
    pub fn add_chained_operand(&mut self, method: &str, rule: ChainedOperandRule) {
        let rules = entry(&mut self.chained_operands, method);
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }

    /// The collection-or-element contracts for `method`, empty when none.
    pub fn chained_operands(&self, method: &str) -> &[ChainedOperandRule] {
        find(&self.chained_operands, method).map_or(&[], Vec::as_slice)
    }

    /// Records that `class::method`'s declared union collapses to `then` when the call writes no
    /// argument at `unless_given`.
    pub fn add_defaulted(&mut self, class: &str, method: &str, unless_given: u16, then: &str) {
        let branches = entry(&mut self.defaulted, method);
        let branch = DefaultBranch {
            class: class.into(),
            unless_given,
            then: then.into(),
        };
        if !branches.contains(&branch) {
            branches.push(branch);
        }
    }

    /// The default-branch contracts for `method`, empty when none.
    ///
    /// Keyed by method name for the reason [`Self::chained_branches`] is: the commonest answer is
    /// that there is no contract, and it costs one scan of a handful of short strings. Whether the
    /// receiver is one of the declaring classes, and whether the declaration really lists the branch,
    /// are both the caller's -- this crate holds no hierarchy and no types.
    pub fn defaulted_branches(&self, method: &str) -> &[DefaultBranch] {
        find(&self.defaulted, method).map_or(&[], Vec::as_slice)
    }

    /// Records that `class::method` returns the class its argument at `argument` names.
    pub fn add_argument_class(&mut self, class: &str, method: &str, argument: u16) {
        let rules = entry(&mut self.argument_class, method);
        let rule = ArgumentClass {
            class: class.into(),
            argument,
        };
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }

    /// The argument-names-the-class rules for `method`, empty when none.
    ///
    /// Keyed by method name for the reason [`Self::chained_branches`] is: the commonest answer is
    /// that there is no contract, and it costs one scan of a handful of short strings. Whether the
    /// receiver is one of the declaring classes, and whether the declaration is vague enough for
    /// this to be allowed to speak, are both the caller's -- this crate holds no hierarchy and no
    /// types.
    pub fn argument_class_returns(&self, method: &str) -> &[ArgumentClass] {
        find(&self.argument_class, method).map_or(&[], Vec::as_slice)
    }

    /// Records how a framework writes "what documents this is written on another declaration".
    ///
    /// `{@inheritdoc}` is PHP's own way of saying it and needs no contract. A framework can have a
    /// second: Drupal's coding standard writes `Implements hook_form_alter().` and nothing more,
    /// because what the parameters mean is documented on the hook rather than on each of the hundreds
    /// of implementations -- and a rule demanding `@param` there reports the standard as a defect.
    pub fn add_documented_elsewhere(
        &mut self,
        lead: &str,
        names: &str,
        implementers: Option<&str>,
        dispatched: Option<&str>,
    ) {
        let rule = DocumentedByRule {
            lead: lead.into(),
            names: names.into(),
            implementers: implementers.map(Into::into),
            dispatched: dispatched.map(Into::into),
        };
        if !self.documented_elsewhere.contains(&rule) {
            self.documented_elsewhere.push(rule);
        }
    }

    /// Records that a framework shows the docblock of a declaration named like this to a person.
    ///
    /// Drupal's update descriptions: what `update.php` prints beside a pending update is that
    /// function's whole docblock, so the tags a documentation rule would ask for become words in a
    /// sentence somebody reads. Required *and* closed to tags, which is why it is not a second
    /// spelling of `add_documented_elsewhere`.
    pub fn add_user_facing_docblock(&mut self, names: &str, numbered: bool) {
        let rule = UserFacingDocblockRule {
            names: names.into(),
            numbered,
        };
        if !self.user_facing_docblocks.contains(&rule) {
            self.user_facing_docblocks.push(rule);
        }
    }

    /// Whether some framework shows the docblock of a declaration called this to a person.
    ///
    /// Empty by default, so a project with no framework pays one emptiness check per declaration a
    /// documentation rule looks at.
    pub fn user_facing_docblock(&self, name: &str) -> bool {
        self.user_facing_docblocks
            .iter()
            .any(|rule| rule.covers(name))
    }
}
