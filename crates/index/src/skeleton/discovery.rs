//! Which classes a framework discovers and runs, and which members a project's configuration names.

use super::*;

/// How far a discovery rule follows a hierarchy down.
///
/// A base, the abstract one under it and the class somebody wrote is three; the rest is a guard
/// against a cycle rather than a depth anybody reaches.
const DISCOVERY_DEPTH: usize = 8;

impl ProjectSkeleton {
    pub fn set_discovered_supertypes(&mut self, supertypes: Vec<Box<str>>) {
        self.discovered_supertypes = supertypes;
    }

    /// Every class a framework builds because of what it inherits, fully qualified and lowercased.
    ///
    /// Walked from the ancestor down, which is the direction `implementers_of` answers, and
    /// repeated while the set grows so an intermediate base is not a wall. Bounded, because a
    /// cycle in a broken hierarchy is a thing a checkout can hold.
    pub fn discovered_by_inheritance(&self) -> std::collections::HashSet<String> {
        let mut found: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut asking: Vec<String> = self
            .discovered_supertypes
            .iter()
            .map(|name| name.to_string())
            .collect();
        for _ in 0..DISCOVERY_DEPTH {
            let mut next = Vec::new();
            for ancestor in asking.drain(..) {
                for (_, class) in self.implementers_of(&ancestor) {
                    let fqn = class.fqn().as_str().to_ascii_lowercase();
                    if found.insert(fqn.clone()) {
                        next.push(class.fqn().as_str().to_owned());
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            asking = next;
        }
        found
    }

    /// Whether a framework builds this class because of what it inherits.
    ///
    /// The per-class half of [`Self::discovered_by_inheritance`], which answers the same question
    /// by walking *down* from every discovered supertype -- a pass over the whole index, which a
    /// report can afford once and a keystroke cannot. Asked about one class it is a climb up that
    /// class's own ancestors, bounded by [`DISCOVERY_DEPTH`]: the `NeverReturns` shape, where what
    /// is expensive is the enumeration and nobody asking about one class needs it.
    pub fn inherits_a_discovered_supertype(&self, fqn: &str) -> bool {
        self.inherits_any_of(fqn, &self.discovered_supertypes)
    }

    /// Whether a framework runs this class and catches what it throws -- see `runs_and_catches`.
    pub fn is_run_by_a_framework(&self, fqn: &str) -> bool {
        self.inherits_any_of(fqn, &self.run_supertypes)
    }

    /// Whether `fqn` is, or inherits, any name in `supertypes`.
    ///
    /// One climb for both lists rather than one per list. The two questions a provider can answer
    /// with a set of base classes -- does the framework *build* this, does the framework *run* it
    /// -- are different questions about the same hierarchy, and §8.1's oldest form is two copies of
    /// one walk that learn a new case separately. The lists stay apart because what they mean does;
    /// the walk does not.
    pub(crate) fn inherits_any_of(&self, fqn: &str, supertypes: &[Box<str>]) -> bool {
        if supertypes.is_empty() {
            return false;
        }

        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut asking = vec![fqn.trim_start_matches('\\').to_ascii_lowercase()];
        for _ in 0..DISCOVERY_DEPTH {
            let mut next = Vec::new();
            for name in asking.drain(..) {
                if supertypes
                    .iter()
                    .any(|supertype| supertype.eq_ignore_ascii_case(&name))
                {
                    return true;
                }
                let Some(class) = ClassSource::class(self, &name) else {
                    continue;
                };
                // Traits too: Drupal's own base classes are assembled from them, and a trait that
                // pulls in a discovered base is the same statement as extending it.
                for above in class
                    .extends
                    .iter()
                    .chain(class.implements)
                    .chain(class.uses)
                {
                    let above = above
                        .fqn
                        .as_str()
                        .trim_start_matches('\\')
                        .to_ascii_lowercase();
                    if seen.insert(above.clone()) {
                        next.push(above);
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            asking = next;
        }
        false
    }

    /// Whether `fqn` sits in a namespace a framework scans, so nothing has to name it.
    ///
    /// A whole segment, not a substring: `App\Plugin\Foo` is one and `App\PluginHelper` is not.
    pub fn is_discovered(&self, fqn: &str) -> bool {
        self.discovered_namespaces.iter().any(|segment| {
            fqn.split('\\')
                .any(|part| part.eq_ignore_ascii_case(segment))
        })
    }

    pub fn set_config_sites(&mut self, sites: Vec<crate::ConfigSite>) {
        self.config_sites = sites;
    }

    /// Every place the configuration writes `class::member`, which is how a route names a
    /// controller's action.
    ///
    /// Matched on the class as written. A route naming a subclass whose action is declared in a
    /// parent is not found, which under-reports rather than rewrites the wrong line -- and a
    /// controller declaring its own actions, which is what they do, is found.
    pub fn config_sites_calling<'a>(
        &'a self,
        class: &'a str,
        member: &'a str,
    ) -> impl Iterator<Item = (&'a crate::ConfigSite, phrost_model::TextRange)> + 'a {
        self.config_sites_naming(class).filter_map(move |site| {
            let (written, at) = site.member.as_ref()?;
            written.eq_ignore_ascii_case(member).then_some((site, *at))
        })
    }

    /// Every class the configuration names, once each is not promised -- a caller collecting them
    /// into a set gets that for free.
    pub fn config_named_classes(&self) -> impl Iterator<Item = &str> + '_ {
        self.config_sites
            .iter()
            .map(|site| &*site.name)
            // A site that names a member and no class -- a container `factory`'s bare method --
            // says nothing about any class, and an empty name would match one only by accident.
            .filter(|name| !name.is_empty())
    }

    /// Whether the configuration writes this member name anywhere.
    ///
    /// The per-name half of [`Self::config_named_members`], for a reader judging one declaration
    /// rather than collecting the lot: a route's `_controller`, a service's `factory` method.
    /// Matched on the name alone, as the rest of this rule is -- see `config_sites_calling` for
    /// the paired question, which a reader that already knows the class asks instead.
    /// Whether something that is not a call written in PHP reaches this member.
    ///
    /// Three sources in one question, because asking it in two places is how the editor's
    /// `unused-declaration` and the `phrost unused` report came to disagree about 46 findings on
    /// one real project: the report had the framework's discovery and the configuration and not
    /// the template, while its own module doc listed all three. Nothing fails when one of two
    /// assemblies of a rule is missing a case, which is why there is one assembly now.
    pub fn member_is_reached_without_a_call(&self, owner: &str, name: &str) -> bool {
        self.is_discovered(owner)
            || self.inherits_a_discovered_supertype(owner)
            || self.config_names_member(name)
            || self.a_template_writes(name)
    }

    pub fn config_names_member(&self, name: &str) -> bool {
        self.config_sites.iter().any(|site| {
            site.member
                .as_ref()
                .is_some_and(|(written, _)| written.eq_ignore_ascii_case(name))
        })
    }

    /// Every member name the configuration writes, lowercased.
    pub fn config_named_members(&self) -> impl Iterator<Item = String> + '_ {
        self.config_sites
            .iter()
            .filter_map(|site| site.member.as_ref())
            .map(|(name, _)| name.to_ascii_lowercase())
    }

    /// Every place the configuration writes `fqn`, which is every reference to it outside PHP.
    pub fn config_sites_naming<'a>(
        &'a self,
        fqn: &'a str,
    ) -> impl Iterator<Item = &'a crate::ConfigSite> + 'a {
        let fqn = fqn.trim_start_matches('\\');
        self.config_sites
            .iter()
            // Case-insensitively, as PHP resolves a class name and as the rest of this index does.
            .filter(move |site| site.name.eq_ignore_ascii_case(fqn))
    }
}
