//! What a framework's container builds, and which static calls reach into it from outside.
//!
//! A class the container constructs can be handed what it needs; a static call that fetches the
//! same thing from the container -- a service locator -- is then a dependency nobody can see or
//! replace. Which classes are built and which calls reach in are the framework's facts, contributed
//! as strings like everything else here.

use super::{ReturnContracts, catalogs::CatalogValue};

/// One static call that reaches into the container.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ContainerReachRule {
    /// The class the call is made on.
    pub class: Box<str>,
    /// Whether a class descending from it counts: `File::load()` is the entity base's `load`.
    pub descendants: bool,
    /// The methods that reach in, or empty when every static call on the class does.
    pub methods: Vec<Box<str>>,
    /// What to hand the class instead, for the message.
    pub instead: Box<str>,
}

/// The static method a container builds a class through.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ContainerFactoryRule {
    /// The interface whose implementers it builds.
    pub interface: Box<str>,
    /// Its first parameter is the container.
    pub method: Box<str>,
    /// The container's own method that hands out a service by its id.
    pub fetch: Box<str>,
}

/// The keys a container's configuration defines a service with.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DefinitionFileRule {
    /// Matched against the end of the file's name.
    pub in_files: Box<str>,
    /// The key naming the class, for a definition whose id is not one.
    pub class: Box<str>,
    /// The key listing what the constructor is handed, in its order.
    pub arguments: Box<str>,
    /// The key that says the container works the arguments out from the constructor's types.
    pub automatic: Box<str>,
    /// Keys that settle the arguments some other way: a definition with one is not extended.
    pub otherwise: Vec<Box<str>>,
    /// What an argument that is a service opens with.
    pub reference: Box<str>,
}

/// The container rules every framework present contributed.
#[derive(Debug, Default)]
pub(super) struct ContainerRules {
    /// Interfaces whose implementers the container constructs.
    built_through: Vec<ContainerFactoryRule>,
    /// Catalogs whose entries are classes the container constructs.
    built_from: Vec<Box<str>>,
    reaches: Vec<ContainerReachRule>,
    definitions: Vec<DefinitionFileRule>,
}

impl ReturnContracts {
    /// An interface whose implementers the container constructs through their own static `method`,
    /// which reads what it needs from the container it is handed with `fetch`.
    pub fn add_container_factory(&mut self, interface: &str, method: &str, fetch: &str) {
        let rule = ContainerFactoryRule {
            interface: interface.trim_start_matches('\\').into(),
            method: method.into(),
            fetch: fetch.into(),
        };
        if !self.container.built_through.contains(&rule) {
            self.container.built_through.push(rule);
        }
    }

    /// How the configuration behind a container catalog writes a definition.
    pub fn add_container_definitions(&mut self, rule: DefinitionFileRule) {
        if !self.container.definitions.contains(&rule) {
            self.container.definitions.push(rule);
        }
    }

    /// A catalog whose entries are classes the container constructs: a service id names one.
    pub fn add_container_catalog(&mut self, catalog: &str) {
        let catalog = Box::from(catalog);
        if !self.container.built_from.contains(&catalog) {
            self.container.built_from.push(catalog);
        }
    }

    /// A static call on `class` -- or on a class descending from it -- that reaches into the
    /// container: any of `methods`, or every one when there are none.
    pub fn add_container_reach(
        &mut self,
        class: &str,
        descendants: bool,
        methods: &[&str],
        instead: &str,
    ) {
        let rule = ContainerReachRule {
            class: class.trim_start_matches('\\').into(),
            descendants,
            methods: methods.iter().map(|&method| method.into()).collect(),
            instead: instead.into(),
        };
        if !self.container.reaches.contains(&rule) {
            self.container.reaches.push(rule);
        }
    }

    pub fn container_factories(&self) -> &[ContainerFactoryRule] {
        &self.container.built_through
    }

    pub fn container_definitions(&self) -> &[DefinitionFileRule] {
        &self.container.definitions
    }

    /// Every service the configuration registers with a class to it: the id, and the class.
    ///
    /// A scan of every entry, in no order: asked for one name a person is standing on.
    pub fn container_services(&self) -> impl Iterator<Item = (&str, &str)> {
        self.container
            .built_from
            .iter()
            .filter_map(|catalog| self.catalogs.get(catalog))
            .flatten()
            .filter_map(|(id, value)| match value {
                CatalogValue::Class(class) => Some((&**id, class.trim_start_matches('\\'))),
                _ => None,
            })
    }

    /// Whether `catalog` is one whose entries the container constructs.
    pub fn is_container_catalog(&self, catalog: &str) -> bool {
        self.container
            .built_from
            .iter()
            .any(|built| &**built == catalog)
    }

    pub fn container_reaches(&self) -> &[ContainerReachRule] {
        &self.container.reaches
    }

    /// Whether a catalog that lists what the container constructs names this class.
    ///
    /// A scan of every entry, asked once per class a file declares, and only on a project whose
    /// framework contributed a reach rule at all.
    pub fn container_builds_by_catalog(&self, class: &str) -> bool {
        let class = class.trim_start_matches('\\');
        self.container.built_from.iter().any(|catalog| {
            self.catalogs.get(catalog).is_some_and(|keys| {
                keys.values().any(|value| {
                    matches!(value, CatalogValue::Class(named)
                        if named.trim_start_matches('\\').eq_ignore_ascii_case(class))
                })
            })
        })
    }
}
