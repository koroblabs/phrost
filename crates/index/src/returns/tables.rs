//! Property tables: reading a property as a lookup in a catalog an earlier call named.

use super::*;

impl ReturnContracts {
    /// Records that reading a property on `class` is a lookup in a table an earlier call named.
    pub fn bind_table(&mut self, class: &str, through: &str, catalog: &str, rows: Option<&str>) {
        let binding = TabledBinding {
            class: class.into(),
            through: through.into(),
            catalog: catalog.into(),
            rows: rows.map(Into::into),
        };
        if !self.tabled.contains(&binding) {
            self.tabled.push(binding);
        }
    }

    /// Every tabled-read rule, whole, for the reason [`Self::magic_properties`] gives.
    pub fn tabled_bindings(&self) -> &[TabledBinding] {
        &self.tabled
    }

    /// Records what one *kind* of value holds, name by name.
    pub fn add_property_table(
        &mut self,
        catalog: &str,
        kind: &str,
        properties: Vec<(Box<str>, Option<BuiltinTy>)>,
        complete: bool,
    ) {
        self.tables.entry(catalog.into()).or_default().insert(
            kind.into(),
            PropertyRows {
                properties,
                complete,
            },
        );
    }

    /// Records a declaration whose body states the properties of the kind it declares.
    pub fn add_declared_table(&mut self, rule: crate::tables::DeclaredTableRule) {
        if !self.declared_tables.contains(&rule) {
            self.declared_tables.push(rule);
        }
    }

    /// Every such rule, whole: a handful of them, scanned per declaration that carries a keyed
    /// attribute at all.
    pub fn declared_table_rules(&self) -> &[crate::tables::DeclaredTableRule] {
        &self.declared_tables
    }

    /// Takes a kind's table away again, for the file that declared it going or changing.
    pub fn withdraw_property_table(&mut self, catalog: &str, kind: &str) {
        if let Some(kinds) = self.tables.get_mut(catalog) {
            kinds.remove(kind);
        }
    }

    /// Records what kind of thing one key of `catalog` is.
    pub fn add_catalog_kind(&mut self, catalog: &str, key: &str, kind: &str) {
        self.kinds
            .entry(catalog.into())
            .or_default()
            .insert(key.into(), kind.into());
    }

    /// What kind of thing a key is, in the framework's own vocabulary.
    pub fn catalog_kind(&self, catalog: &str, key: &str) -> Option<&str> {
        self.kinds.get(catalog)?.get(key).map(|kind| &**kind)
    }

    /// Every complete table, for the pass that interns the shape each describes.
    ///
    /// Owned, because the caller has to hold the type table mutably while it reads these and a
    /// borrow of `self` would be the same borrow.
    pub fn complete_tables(&self) -> Vec<CompleteTable> {
        self.tables
            .iter()
            .flat_map(|(catalog, keys)| {
                keys.iter()
                    .filter(|(_, rows)| rows.complete)
                    .map(|(kind, rows)| (catalog.clone(), kind.clone(), rows.properties.clone()))
            })
            .collect()
    }

    /// What one key of `catalog` holds, or nothing where the project never said.
    pub fn property_table(&self, catalog: &str, key: &str) -> Option<&PropertyRows> {
        let kind = self.catalog_kind(catalog, key)?;
        self.tables.get(catalog)?.get(kind)
    }
}
