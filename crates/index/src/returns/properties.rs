//! Properties and methods a class answers without declaring them: `__get` bindings, method
//! properties, accessors, fluent prefixes, macros, and returns filled or keyed by an argument.

use super::*;

impl ReturnContracts {
    /// Records that `class` answers a property through `__get`, and what one holds.
    pub fn bind_property(&mut self, class: &str, name: PropertyNames, holds: &str, nullable: bool) {
        let binding = PropertyBinding {
            class: class.into(),
            name,
            holds: holds.into(),
            nullable,
        };
        if !self.magic_properties.contains(&binding) {
            self.magic_properties.push(binding);
        }
    }

    /// Records that a property `class` does not declare reads as the method of the same name, then
    /// `through` on its result, where that method returns a `returns`.
    pub fn bind_method_property(
        &mut self,
        class: &str,
        returns: &str,
        through: &str,
        counted: Option<&str>,
        keyed: &[(&str, &str)],
    ) {
        let binding = MethodProperty {
            class: class.into(),
            returns: returns.into(),
            through: through.into(),
            counted: counted.map(Into::into),
            keyed: keyed
                .iter()
                .map(|&(relation, suffix)| (relation.into(), suffix.into()))
                .collect(),
        };
        if !self.method_properties.contains(&binding) {
            self.method_properties.push(binding);
        }
    }

    /// Records that a method declared `prefix` + `Name` on a class below `class` is called `name`,
    /// on that class and on a `builder` for it.
    /// `marked` when a method carrying the rule's marker attribute is called the same way under
    /// its own name -- lowering sets [`phrost_sema::MemberModifiers::is_marked`] on it.
    pub fn bind_prefixed_method(&mut self, class: &str, prefix: &str, builder: &str, marked: bool) {
        let rule = PrefixedMethodRule {
            class: class.into(),
            prefix: prefix.into(),
            builder: builder.into(),
            marked,
        };
        if !self.prefixed_methods.contains(&rule) {
            self.prefixed_methods.push(rule);
        }
    }

    /// Every prefixed-method rule, empty when no framework contributed one.
    pub fn prefixed_methods(&self) -> &[PrefixedMethodRule] {
        &self.prefixed_methods
    }

    /// Every method-backed property rule, empty when no framework contributed one.
    pub fn method_properties(&self) -> &[MethodProperty] {
        &self.method_properties
    }

    /// Records that a property on a class below `class` is read through the accessor its name
    /// spells: `prefix` + studly name + `suffix`, or the camel-cased name returning `attribute`.
    pub fn bind_accessor(&mut self, class: &str, prefix: &str, suffix: &str, attribute: &str) {
        let rule = AccessorRule {
            class: class.into(),
            prefix: prefix.into(),
            suffix: suffix.into(),
            attribute: attribute.into(),
        };
        if !self.accessors.contains(&rule) {
            self.accessors.push(rule);
        }
    }

    pub fn accessors(&self) -> &[AccessorRule] {
        &self.accessors
    }

    /// Records that a class's `__call` answers every name beginning `prefix`, with the receiver.
    pub fn bind_fluent_prefix(&mut self, class: &str, prefix: &str) {
        let rule = FluentPrefixRule {
            class: class.into(),
            prefix: prefix.into(),
        };
        if !self.fluent_prefixes.contains(&rule) {
            self.fluent_prefixes.push(rule);
        }
    }

    pub fn fluent_prefixes(&self) -> &[FluentPrefixRule] {
        &self.fluent_prefixes
    }

    /// Records that `method($name, $closure)` on a class using `provider` gives the class a method
    /// called `$name`.
    pub fn bind_macro_registrar(&mut self, provider: &str, method: &str) {
        let rule = (
            provider.trim_start_matches('\\').into(),
            Box::<str>::from(method),
        );
        if !self.macro_registrars.contains(&rule) {
            self.macro_registrars.push(rule);
        }
    }

    /// The static methods that register a macro, by name.
    pub fn macro_registrars(&self) -> impl Iterator<Item = &str> {
        self.macro_registrars.iter().map(|(_, method)| &**method)
    }

    /// The traits and classes whose users take macros.
    pub fn macro_providers(&self) -> impl Iterator<Item = &str> {
        self.macro_registrars
            .iter()
            .map(|(provider, _)| &**provider)
    }

    /// Records that `class::method`'s bare generic return holds the arguments `rule` states.
    pub fn bind_filled_return(&mut self, method: &str, rule: FilledReturnRule) {
        let rules = entry(&mut self.filled_returns, method);
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }

    /// The filled-return contracts for `method`, empty when none.
    pub fn filled_returns(&self, method: &str) -> &[FilledReturnRule] {
        find(&self.filled_returns, method).map_or(&[], Vec::as_slice)
    }

    /// Records that `class::method` returns the class `key` of `catalog` names.
    pub fn bind_keyed_return(&mut self, method: &str, rule: KeyedReturnRule) {
        let rules = entry(&mut self.keyed_returns, method);
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }

    /// The keyed-return contracts for `method`, empty when none.
    pub fn keyed_returns(&self, method: &str) -> &[KeyedReturnRule] {
        find(&self.keyed_returns, method).map_or(&[], Vec::as_slice)
    }

    /// Records the names a class writes the properties `__get` answers for it under.
    pub fn bind_stated_properties(&mut self, rule: crate::StatedPropertiesRule) {
        if !self.stated.contains(&rule) {
            self.stated.push(rule);
        }
    }

    pub fn stated_property_rules(&self) -> &[crate::StatedPropertiesRule] {
        &self.stated
    }

    /// Every magic-property binding, empty when no framework contributed one.
    ///
    /// The whole list rather than a lookup, because a caller has to test the cheap half -- does the
    /// name match -- before the expensive half, which is whether the receiver descends from the
    /// class. Handing back rows to filter is what lets it choose that order.
    pub fn magic_properties(&self) -> &[PropertyBinding] {
        &self.magic_properties
    }
}
