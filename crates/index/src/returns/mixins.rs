//! Mixins a class behaves as though it wrote, the methods `__call` opens, and where tags are read
//! from.

use super::*;

impl ReturnContracts {
    /// Records that `class` behaves as though it wrote `@mixin` for `mixin`, with `argument` the type
    /// of the tag when it was parameterised.
    pub fn add_implied_mixin(
        &mut self,
        class: &str,
        mixin: phrost_sema::ClassRef,
        argument: Option<phrost_ty::TypeId>,
    ) {
        let (mixins, arguments) = self
            .implied_mixins
            .entry(class.to_ascii_lowercase().into())
            .or_default();
        if !mixins.contains(&mixin) {
            mixins.push(mixin);
            arguments.extend(argument);
        }
    }

    /// The `@mixin` tags a framework says `class` behaves as though it wrote, and their types.
    pub fn implied_mixins_of(
        &self,
        class: &str,
    ) -> (&[phrost_sema::ClassRef], &[phrost_ty::TypeId]) {
        if self.implied_mixins.is_empty() {
            return (&[], &[]);
        }
        self.implied_mixins
            .get(class.to_ascii_lowercase().as_str())
            .map_or((&[], &[]), |(mixins, arguments)| (mixins, arguments))
    }

    /// Records that `class`'s `__call` runs its own declaration of each of `methods`, so a scope PHP
    /// would refuse still reaches them.
    pub fn open_methods(&mut self, class: &str, methods: &[&str]) {
        let opened = self
            .opened_methods
            .entry(class.to_ascii_lowercase().into())
            .or_default();
        for method in methods {
            if !opened
                .iter()
                .any(|known| known.eq_ignore_ascii_case(method))
            {
                opened.push((*method).into());
            }
        }
    }

    /// The methods `class`'s `__call` reopens -- see [`Self::open_methods`].
    pub fn opened_methods_of(&self, class: &str) -> &[Box<str>] {
        if self.opened_methods.is_empty() {
            return &[];
        }
        self.opened_methods
            .get(class.to_ascii_lowercase().as_str())
            .map_or(&[], Vec::as_slice)
    }

    /// Records that a method named `method` returning `X::class` makes `X` a mixin of its class.
    pub fn add_mixin_method(&mut self, method: &str) {
        if !self.mixin_methods.iter().any(|known| &**known == method) {
            self.mixin_methods.push(method.into());
        }
    }

    /// The methods [`Self::add_mixin_method`] named, for lowering to read.
    pub fn mixin_methods(&self) -> &[Box<str>] {
        &self.mixin_methods
    }

    /// Records that `class`'s `@method` tags were generated from `source`'s methods.
    pub fn add_tag_source(&mut self, class: &str, source: phrost_sema::ClassRef) {
        let sources = self
            .tag_sources
            .entry(class.to_ascii_lowercase().into())
            .or_default();
        if !sources.contains(&source) {
            sources.push(source);
        }
    }

    /// The classes `class`'s `@method` tags were generated from -- see [`Self::add_tag_source`].
    pub fn tag_sources_of(&self, class: &str) -> &[phrost_sema::ClassRef] {
        if self.tag_sources.is_empty() {
            return &[];
        }
        self.tag_sources
            .get(class.to_ascii_lowercase().as_str())
            .map_or(&[], Vec::as_slice)
    }
}
