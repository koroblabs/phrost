//! Where a class that is named and not declared would go, and what the name says about it.
//!
//! The place comes off the autoload rules: a file the autoloader cannot find leaves the name as
//! undefined as it was.

use std::path::{Component, PathBuf};

use phrost_hir::{ClassKind, ImportKind, NameRefId};
use phrost_model::TextRange;

use crate::{names::NameReference, view::IndexView};

/// The file a missing class would be written to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlannedClass {
    /// As PHP resolves the written name, without a leading separator.
    pub fqn: String,
    pub path: PathBuf,
    pub strict_types: bool,
}

/// What a class declaration says a name in its header has to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RequiredKind {
    Interface,
    Trait,
}

impl IndexView<'_> {
    /// The full name `reference` stands for and the file it belongs in. `None` when no autoload
    /// rule places it in code the project owns, or something is already there.
    pub fn planned_class(&self, reference: &NameReference) -> Option<PlannedClass> {
        let fqn = self.full_name_of(reference)?;
        let path = self.class_path(&fqn)?;
        if self.class_location(&fqn).is_some() || self.skeleton.holds_path(&path) {
            return None;
        }
        Some(PlannedClass {
            fqn,
            path,
            strict_types: self.current()?.hir().strict_types(),
        })
    }

    /// The name `reference` stands for, fully qualified, whether or not anything declares it.
    pub fn full_name_of(&self, reference: &NameReference) -> Option<String> {
        let open = self.current()?;
        // An import's path is rooted already, and is not among the written names.
        let Some((_, written)) = open
            .hir()
            .name_refs()
            .find(|(_, written)| written.range == reference.range)
        else {
            return Some(reference.path.as_str().to_owned());
        };
        let resolution = open.scope().scope_at(reference.range.start()).resolve(
            written.path.as_str(),
            written.anchor,
            ImportKind::ClassLike,
        );
        resolution
            .candidates()
            .next()
            .map(|candidate| candidate.fqn().to_owned())
    }

    /// The file the longest autoload prefix of `fqn` puts it in, outside every dependency. Among
    /// several directories of one prefix, the one the current file is under.
    fn class_path(&self, fqn: &str) -> Option<PathBuf> {
        let rules = self.skeleton.namespace_rules();
        let matching = |prefix: &str| fqn.starts_with(prefix) && fqn.len() > prefix.len();
        let longest = rules
            .iter()
            .filter(|(prefix, _)| matching(prefix))
            .map(|(prefix, _)| prefix.len())
            .max()?;
        let root = self.skeleton.root()?;
        let owned: Vec<_> = rules
            .iter()
            .filter(|(prefix, _)| prefix.len() == longest && matching(prefix))
            .map(|(_, directory)| directory)
            .filter(|directory| {
                !self.skeleton.is_in_a_dependency(directory)
                    && directory.strip_prefix(root).is_ok_and(|below| {
                        !below.components().any(|part| {
                            matches!(part, Component::Normal(name)
                                if name == "vendor" || name == "node_modules")
                        })
                    })
            })
            .collect();
        let current = self.current_absolute_path();
        let directory = owned
            .iter()
            .find(|directory| {
                current
                    .as_ref()
                    .is_some_and(|file| file.starts_with(directory))
            })
            .or_else(|| owned.first())?;
        let mut path = directory.to_path_buf();
        path.extend(fqn[longest..].split('\\'));
        path.set_extension("php");
        (!self.skeleton.is_in_a_dependency(&path)).then_some(path)
    }

    /// What a class header says about the name written at `range`, where it says anything.
    pub fn required_kind(&self, range: TextRange) -> Option<RequiredKind> {
        let hir = self.current()?.hir();
        let holds = |list| {
            hir.name_ref_list(list)
                .iter()
                .any(|&id: &NameRefId| hir.name_ref(id).range == range)
        };
        hir.classes().find_map(|(_, class)| {
            if holds(class.implements)
                || (class.kind == ClassKind::Interface && holds(class.extends))
            {
                Some(RequiredKind::Interface)
            } else {
                holds(class.uses).then_some(RequiredKind::Trait)
            }
        })
    }

    /// The parameters a constructor of the class at `name`, to be called `fqn`, would take to fit
    /// the `new` written there: `\App\Order $order`, `mixed $value`. Empty where there is no `new`
    /// or it passes nothing.
    pub fn constructor_parameters(&self, name: TextRange, fqn: &str) -> Vec<String> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        let calls = self.file_calls();
        let Some(call) = calls.iter().find(|call| {
            matches!(call.target, phrost_body::CallTarget::Constructor(_))
                && call.callee_range.contains_range(name)
        }) else {
            return Vec::new();
        };
        let class = phrost_model::display_name(fqn);
        let namespace = fqn.rsplit_once('\\').map_or("", |(namespace, _)| namespace);
        let mut names: Vec<String> = Vec::new();
        let mut parameters = Vec::new();
        for argument in &call.arguments {
            // A variadic parameter cannot be promoted, and PHP lets a constructor be handed more
            // than it declares.
            if argument.spread {
                break;
            }
            let base = argument
                .name
                .as_ref()
                .map(|name| name.as_str().to_owned())
                .or_else(|| Self::name_written(self.text_in(argument.range).unwrap_or_default()))
                .unwrap_or_else(|| "value".to_owned());
            let mut unique = base.clone();
            let mut again = 2;
            while names
                .iter()
                .any(|taken| taken.eq_ignore_ascii_case(&unique))
            {
                unique = format!("{base}{again}");
                again += 1;
            }
            names.push(unique.clone());
            let hint = phrost_body::value_path_of(hir, argument.value)
                .and_then(|path| self.hint_of_value(hir, argument.range.start(), &path, &class))
                .map(|hint| {
                    // Rooted unless it lives beside the new class: the new file imports nothing.
                    let short = hint
                        .ty
                        .strip_prefix('\\')
                        .and_then(|named| named.strip_prefix(namespace))
                        .and_then(|below| below.strip_prefix('\\'))
                        .filter(|below| !namespace.is_empty() && !below.contains('\\'))
                        .unwrap_or(&hint.ty);
                    match hint.nullable {
                        true => format!("?{short}"),
                        false => short.to_owned(),
                    }
                });
            // A readonly property has to be typed.
            let hint = hint.as_deref().unwrap_or("mixed");
            parameters.push(format!("{hint} ${unique}"));
        }
        parameters
    }
}
