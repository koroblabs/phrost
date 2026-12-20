//! The filters, functions and tests a Twig template calls by name, and what runs each.
//!
//! An extension declares each by constructing it -- `new TwigFilter('t', 't')` -- and the index keeps
//! every such construction, Twig's own and a dependency's included (see `phrost_index::constructions`).
//! So a name in a template is a key of the catalog the Twig provider named for its kind, and what
//! runs it is a PHP function or method the engine already knows: where it is, what it says it
//! returns, what its docblock says.

use phrost_index::constructions::{Callable, ConstructionSite};
use phrost_model::{FileId, TextRange};
use phrost_sema::MemberKind;
use phrost_twig::CalledKind;

use super::variables::{TwigCandidate, TwigCandidateKind};
use crate::{location::SymbolLocation, resolve::Held, view::IndexView};

/// Which of the three a template calls by name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TwigCallableKind {
    Filter,
    Function,
    Test,
}

impl TwigCallableKind {
    pub(super) fn of(kind: CalledKind) -> Self {
        match kind {
            CalledKind::Filter => Self::Filter,
            CalledKind::Function => Self::Function,
            CalledKind::Test => Self::Test,
        }
    }
}

/// What a filter, function or test a template calls is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TwigCallable {
    pub kind: TwigCallableKind,
    pub name: Box<str>,
    /// The class whose extension declares it, and where its name is written there.
    pub declarer: Box<str>,
    pub declared: (FileId, TextRange),
    /// The PHP that runs it, when a function or a method does -- `None` for a closure, or for one
    /// the compiler writes in place.
    pub runs: Option<Box<SymbolLocation>>,
}

impl IndexView<'_> {
    /// The construction declaring the callable of this kind and name, the first in file order.
    fn twig_construction(
        &self,
        kind: TwigCallableKind,
        name: &str,
    ) -> Option<(FileId, &ConstructionSite)> {
        let catalog = self.twig_catalog(kind)?;
        // Twig's own names are case-sensitive, and so is this.
        self.skeleton
            .constructions_in(catalog)
            .into_iter()
            .find(|(_, site)| *site.key == *name)
    }

    fn twig_catalog(&self, kind: TwigCallableKind) -> Option<&str> {
        let [filters, functions, tests] = self.skeleton.returns().twig_callables()?;
        Some(match kind {
            TwigCallableKind::Filter => filters,
            TwigCallableKind::Function => functions,
            TwigCallableKind::Test => tests,
        })
    }

    /// What the filter, function or test called `name` is.
    pub(super) fn twig_callable(&self, kind: TwigCallableKind, name: &str) -> Option<TwigCallable> {
        let (file, site) = self.twig_construction(kind, name)?;
        Some(TwigCallable {
            kind,
            name: name.into(),
            declarer: site.declarer.clone(),
            declared: (file, site.key_range),
            runs: self.callable_location(&site.callable).map(Box::new),
        })
    }

    fn callable_location(&self, callable: &Callable) -> Option<SymbolLocation> {
        match callable {
            Callable::Function(name) => self.function_location(name),
            Callable::Method { class, method } => {
                self.member_location(class, MemberKind::Method, method)
            }
            Callable::Unnamed => None,
        }
    }

    /// What the callable of this kind and name returns, as its PHP declares.
    pub(super) fn twig_callable_returns(&self, kind: TwigCallableKind, name: &str) -> Option<Held> {
        match &self.twig_construction(kind, name)?.1.callable {
            Callable::Function(function) => Some(Held::Stored {
                ty: self.function_return(function)?,
                scope: None,
            }),
            Callable::Method { class, method } => {
                self.member_held(class, MemberKind::Method, method)
            }
            Callable::Unnamed => None,
        }
    }

    /// Every filter, function and test `text` calls that no extension declares.
    ///
    /// Twig compiles a template before it renders a line of it, and a name no loaded extension
    /// declares is `Unknown "trnas" filter` at that point -- so a miss here is a template that cannot
    /// render, wherever the call sits. The index keeps every extension's declarations, Twig's own
    /// and a dependency's, so a name it does not hold is one nothing declares; an extension the
    /// project never adds to its environment only makes this say less.
    pub(crate) fn twig_callable_problems(
        &self,
        text: &str,
    ) -> Vec<crate::configuration::ConfigProblem> {
        if self.skeleton.returns().twig_callables().is_none() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let reading = phrost_twig::read(text);
        for called in &reading.called {
            let Some(name) = text
                .get(called.name.clone())
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let kind = TwigCallableKind::of(called.kind);
            // `{% from 'forms.twig' import field %}` makes `field()` a macro, which is written as a
            // function call and is one no extension declares. Wherever in the template it is
            // imported: what a person reads as the same name is, and saying otherwise about a tag
            // above or below is a scope rule this would be the only reader of.
            if kind == TwigCallableKind::Function
                && reading.bindings.iter().any(|binding| {
                    binding.name == name && binding.kind == phrost_twig::BindingKind::Macro
                })
            {
                continue;
            }
            if self.twig_construction(kind, name).is_some() {
                continue;
            }
            let Some(catalog) = self.twig_catalog(kind) else {
                continue;
            };
            out.push(crate::configuration::ConfigProblem {
                range: called.name.clone(),
                used: crate::catalog_uses::CatalogUse {
                    key: name.into(),
                    range: TextRange::default(),
                    catalog: catalog.into(),
                    known: false,
                    closed: true,
                    nearest: self.nearest_twig_callable(kind, name),
                },
            });
        }
        out
    }

    /// The one declared name a single edit away, as a catalog's near miss is found.
    fn nearest_twig_callable(&self, kind: TwigCallableKind, name: &str) -> Option<Box<str>> {
        let names = self.twig_callable_names(kind);
        phrost_index::ReturnContracts::nearest_of(name, names.iter().map(|found| &*found.name))
            .map(Into::into)
    }

    /// Every callable of this kind a template can call, each once, with what runs it beside it.
    pub(super) fn twig_callable_names(&self, kind: TwigCallableKind) -> Vec<TwigCandidate> {
        let Some(catalog) = self.twig_catalog(kind) else {
            return Vec::new();
        };
        let mut found: Vec<TwigCandidate> = Vec::new();
        for (_, site) in self.skeleton.constructions_in(catalog) {
            if found.iter().any(|known| *known.name == *site.key) {
                continue;
            }
            found.push(TwigCandidate {
                name: site.key.clone(),
                detail: match &site.callable {
                    Callable::Function(function) => Some(format!("{function}()").into()),
                    Callable::Method { class, method } => {
                        Some(format!("{}::{method}()", phrost_model::short_name(class)).into())
                    }
                    Callable::Unnamed => None,
                },
                kind: match kind {
                    TwigCallableKind::Filter => TwigCandidateKind::Filter,
                    TwigCallableKind::Function | TwigCallableKind::Test => {
                        TwigCandidateKind::Function
                    }
                },
            });
        }
        found.sort_by(|left, right| left.name.cmp(&right.name));
        found
    }
}
