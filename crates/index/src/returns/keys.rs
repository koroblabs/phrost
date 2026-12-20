//! Catalog keys named by attributes, derived from names, and bound to array keys.

use super::*;

impl ReturnContracts {
    /// Records that an attribute's named argument is a key in `catalog`.
    pub fn name_keys_with(&mut self, attribute: &str, argument: &str, catalog: &str) {
        self.keys_with(attribute, RuleArgument::Named(argument.into()), catalog);
    }

    /// The same, for an attribute whose id the call writes without naming it.
    ///
    /// `#[FormElement('textfield')]`: the constructor names the parameter and the call does not, so
    /// there is nothing but the position to match. Kept apart from [`Self::name_keys_with`] rather
    /// than folded into it with an optional name, because the two are different facts and a rule
    /// that matched both would claim a key from any spelling.
    pub fn position_keys_with(&mut self, attribute: &str, position: u16, catalog: &str) {
        self.keys_with(attribute, RuleArgument::At(position), catalog);
    }

    fn keys_with(&mut self, attribute: &str, argument: RuleArgument, catalog: &str) {
        let rule = AttributeKeyRule {
            attribute: attribute.into(),
            argument,
            catalog: catalog.into(),
        };
        if !self.attribute_keys.contains(&rule) {
            self.attribute_keys.push(rule);
        }
    }

    /// Records that a declaration spells catalog keys out of two of its own arguments.
    pub fn derive_keys_with(
        &mut self,
        attribute: &str,
        keys_of: &str,
        named_after: &str,
        spelling: &str,
        rewrite: &[(&str, &str)],
        catalog: &str,
    ) {
        let rule = DerivedKeyRule {
            attribute: attribute.into(),
            keys_of: RuleArgument::Named(keys_of.into()),
            named_after: RuleArgument::Named(named_after.into()),
            spelling: spelling.into(),
            rewrite: rewrite
                .iter()
                .map(|(from, to)| ((*from).into(), (*to).into()))
                .collect(),
            catalog: catalog.into(),
        };
        if !self.derived_keys.contains(&rule) {
            self.derived_keys.push(rule);
        }
    }

    /// Records that a declaration's own name carries a catalog key.
    pub fn derive_names_with(&mut self, prefixed_by: &str, or_prefix: &str, catalog: &str) {
        let rule = DerivedNameRule {
            prefixed_by: prefixed_by.into(),
            or_prefix: or_prefix.into(),
            catalog: catalog.into(),
        };
        if !self.derived_names.contains(&rule) {
            self.derived_names.push(rule);
        }
    }

    /// Whether any framework reads a key out of a name at all, which gates the walk that would look.
    pub fn derives_any_name(&self) -> bool {
        !self.derived_names.is_empty()
    }

    /// The catalog key a declaration's name carries, as `(catalog, key)`.
    ///
    /// The **longest** prefix wins, so `app_core_notifications_alter` claims `notifications_alter`
    /// rather than a module called `app` claiming `core_notifications_alter`. Split at each separator
    /// and looked up, rather than tried against every prefix: a checkout has 763 installed extensions
    /// and a name has four underscores.
    pub fn name_key_of(&self, name: &str) -> Option<(&str, Box<str>)> {
        for rule in &self.derived_names {
            if let Some(rest) = name.strip_prefix(&*rule.or_prefix)
                && !rule.or_prefix.is_empty()
                && !rest.is_empty()
            {
                return Some((&rule.catalog, rest.into()));
            }
            // From the last separator back, so the first prefix that is a key is the longest one.
            let mut at = name.len();
            while let Some(cut) = name[..at].rfind('_') {
                at = cut;
                if self.catalog_holds(&rule.prefixed_by, &name[..cut]) {
                    let rest = &name[cut + 1..];
                    if !rest.is_empty() {
                        return Some((&rule.catalog, rest.into()));
                    }
                }
            }
        }
        None
    }

    /// Every derived key one declaration's literals spell, as `(catalog, key, detail)`.
    ///
    /// Given all the literals of one declaration, because a derived key needs two of them at once:
    /// the entry that supplies the key half and the argument that names it. A class declares one of
    /// these attributes, so "the literals of this declaration" is the occurrence.
    pub fn derived_keys_of<'a>(
        &'a self,
        attribute: &str,
        literals: &'a [(AttributeArgument, &'a str, Option<&'a str>)],
    ) -> Vec<(&'a str, Box<str>, &'a str)> {
        if self.derived_keys.is_empty() {
            return Vec::new();
        }
        let written = attribute.rsplit('\\').next().unwrap_or(attribute);
        let mut found = Vec::new();
        for rule in &self.derived_keys {
            if !rule.attribute.eq_ignore_ascii_case(written) {
                continue;
            }
            let Some(name) = literals.iter().find_map(|(argument, value, key)| {
                (key.is_none() && rule.named_after.matches(argument)).then_some(*value)
            }) else {
                continue;
            };
            for (argument, value, key) in literals {
                let Some(key) = key else { continue };
                if rule.keys_of.matches(argument) {
                    found.push((&*rule.catalog, rule.spell(name, key), *value));
                }
            }
        }
        found
    }

    /// Whether any framework derives keys at all, which gates the walk that would look.
    pub fn derives_any_key(&self) -> bool {
        !self.derived_keys.is_empty()
    }

    /// The catalog a written attribute's argument is a key in, if a framework said so.
    ///
    /// `attribute` is compared by its last segment: `#[ContentEntityType(...)]` and
    /// `#[\Drupal\Core\Entity\Attribute\ContentEntityType(...)]` are the same attribute written
    /// two ways, and both appear in real code.
    pub fn catalog_of_attribute(
        &self,
        attribute: &str,
        argument: &AttributeArgument,
    ) -> Option<&str> {
        let written = attribute.rsplit('\\').next().unwrap_or(attribute);
        self.attribute_keys
            .iter()
            .find(|rule| {
                rule.attribute.eq_ignore_ascii_case(written) && rule.argument.matches(argument)
            })
            .map(|rule| &*rule.catalog)
    }

    /// Whether any framework named an attribute argument at all.
    ///
    /// The gate that keeps ingest from walking a file's attribute literals when nothing would read
    /// them, which is every project with no framework detected.
    pub fn names_any_attribute_key(&self) -> bool {
        !self.attribute_keys.is_empty()
    }

    /// Records that the value written under `key` in an array literal indexes `catalog`.
    pub fn bind_array_key(&mut self, key: &str, catalog: &str) {
        let catalogs = match self.array_keys.iter().position(|(name, _)| &**name == key) {
            Some(at) => &mut self.array_keys[at].1,
            None => {
                self.array_keys.push((key.into(), Vec::new()));
                &mut self.array_keys.last_mut().expect("just pushed").1
            }
        };
        let catalog: Box<str> = catalog.into();
        if !catalogs.contains(&catalog) {
            catalogs.push(catalog);
        }
    }

    /// The catalogs the value written under `key` indexes, empty when no framework bound it.
    ///
    /// Exactly, not case-folded: an array key is compared byte for byte by PHP itself, so `'#Type'`
    /// reaches a slot nothing reads and must not be answered for.
    pub fn array_key_catalogs(&self, key: &str) -> &[Box<str>] {
        self.array_keys
            .iter()
            .find(|(name, _)| &**name == key)
            .map_or(&[], |(_, catalogs)| catalogs.as_slice())
    }

    /// Whether any framework bound an array key at all.
    ///
    /// The gate that keeps a request from walking a file's array literals when nothing would read
    /// one, which is every project with no framework detected.
    pub fn binds_any_array_key(&self) -> bool {
        !self.array_keys.is_empty()
    }
}
