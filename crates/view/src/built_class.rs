//! How a class the container builds is handed what it needs, as something that hands it one thing
//! more sees it.
//!
//! The second half of injecting a service. Four ways, and which one a class uses is written in the
//! class or in the configuration that defines it:
//!
//! - its own factory passes the constructor arguments: `return new static($container->get('a'))`;
//! - its own factory fills the instance in: `$form = parent::create($container); ...; return $form;`;
//! - it inherits the factory, and overriding it is how a class says it needs something of its own;
//! - a service definition lists the arguments, in a file that is not PHP.
//!
//! Anything else -- a factory that decides between two objects, one that passes the container on --
//! answers nothing. Half of a dependency added is a class that does not construct.

use std::sync::Arc;

use phrost_hir::{MemberData, body::ExprData, body::StmtData};
use phrost_index::DefinitionFileRule;
use phrost_model::{Name, TextRange, TextSize};
use phrost_sema::MemberKind;

use crate::{overridable::OverridableMethod, resolve::HIERARCHY_DEPTH, view::IndexView};

/// A class the container builds: see the module docs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BuiltClass {
    pub class: Name,
    /// Where its first method's lines begin, docblock included: a property goes above it, and so
    /// does a constructor the class does not have.
    pub first_method: TextSize,
    pub constructor: Option<DeclaredConstructor>,
    pub handed_by: HandedBy,
}

/// The constructor a class declares itself.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeclaredConstructor {
    pub name_range: TextRange,
    /// Each parameter as written, modifiers and default included.
    pub params: Vec<TextRange>,
    /// Whether one may be left out. A required parameter written after it is deprecated, and
    /// written before it moves every argument somebody passes.
    pub takes_optional: bool,
    /// The words its last promoted parameter opens with: `private readonly`.
    pub promotes_as: Option<String>,
}

/// Where the container's own factory is, and what the class's version of it calls the container.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum HandedBy {
    /// `new static(...)`, returned by the class's own factory.
    Arguments {
        container: Name,
        fetch: Box<str>,
        call: TextRange,
        arguments: Vec<TextRange>,
    },
    /// The instance the class's own factory fills in, and the statement returning it.
    Instance {
        container: Name,
        fetch: Box<str>,
        instance: Name,
        returned: TextRange,
    },
    /// The factory the class inherits, as it would declare it.
    Inherited {
        factory: OverridableMethod,
        fetch: Box<str>,
    },
    /// Every place the configuration names the class, in files that define services.
    Definition {
        sites: Vec<(Arc<std::path::Path>, TextRange)>,
        rule: DefinitionFileRule,
    },
}

impl IndexView<'_> {
    /// How the class around `at` is handed what it needs, when the container builds it.
    pub fn built_class_at(&self, at: TextSize) -> Option<BuiltClass> {
        let contracts = self.skeleton.returns();
        if contracts.container_factories().is_empty() {
            return None;
        }
        let open = self.current()?;
        let (hir, text) = (open.hir(), open.text());
        let (_, class) = hir
            .classes()
            .filter(|(_, class)| Self::in_class_scope(class, at))
            .min_by_key(|(_, class)| class.body_range.len())?;
        if class.is_anonymous
            || class.kind != phrost_hir::ClassKind::Class
            || class.modifiers.is_abstract
        {
            return None;
        }
        let fqn = self.enclosing_class(at)?;
        let methods: Vec<&MemberData> = hir
            .member_list(class.members)
            .iter()
            .map(|&member| hir.member(member))
            .filter(|member| member.kind == phrost_hir::MemberKind::Method && !member.from_docblock)
            .collect();
        let own = |name: &str| {
            methods
                .iter()
                .find(|method| method.name.as_str().eq_ignore_ascii_case(name))
                .copied()
        };

        let first = methods
            .iter()
            .min_by_key(|method| method.full_range.start())?;
        let first = first.docblock.map_or(first.full_range.start(), |docblock| {
            hir.docblock(docblock)
                .range
                .start()
                .min(first.full_range.start())
        });
        let line = text[..usize::from(first)].rfind('\n')? + 1;
        // Something before it on its line is a layout an insertion there would break up.
        if !text[line..usize::from(first)].trim().is_empty() {
            return None;
        }

        let constructor = own("__construct").map(|method| {
            let params: Vec<_> = hir
                .param_list(method.params)
                .iter()
                .map(|&param| hir.param(param))
                .collect();
            DeclaredConstructor {
                name_range: method.name_range,
                takes_optional: params
                    .iter()
                    .any(|param| param.has_default || param.is_variadic),
                promotes_as: params.iter().rev().find_map(|param| {
                    let promotion = param.promotion.as_ref()?;
                    Some(match promotion.modifiers.is_readonly() {
                        true => format!("{} readonly", promotion.visibility.as_str()),
                        false => promotion.visibility.as_str().to_owned(),
                    })
                }),
                params: params.iter().map(|param| param.full_range).collect(),
            }
        });
        let inherits_constructor = constructor.is_none()
            && self
                .members(fqn.as_str())
                .find(MemberKind::Method, "__construct")
                .is_some();

        let factory = contracts
            .container_factories()
            .iter()
            .find(|factory| self.descends_from(fqn.as_str(), &factory.interface, HIERARCHY_DEPTH));
        let handed_by = match factory.map(|factory| (factory, own(&factory.method))) {
            Some((factory, Some(method))) => {
                self.handed_by_own_factory(method, &factory.fetch, &fqn)?
            }
            _ if contracts.container_builds_by_catalog(fqn.as_str()) => {
                self.handed_by_definition(&fqn)?
            }
            Some((factory, None)) => HandedBy::Inherited {
                factory: self
                    .overridable_methods(fqn.as_str(), |name| {
                        name.eq_ignore_ascii_case(&factory.method)
                    })
                    .into_iter()
                    .find(|method| method.is_static && !method.is_required)?,
                fetch: factory.fetch.clone(),
            },
            None => return None,
        };

        match handed_by {
            // A constructor's signature is what a subclass calls and what an inherited one takes,
            // and neither is this class's to change.
            HandedBy::Arguments { .. } | HandedBy::Definition { .. } => {
                if inherits_constructor || !self.skeleton.implementers_of(fqn.as_str()).is_empty() {
                    return None;
                }
            }
            // The factory fills the property in once the constructor has run.
            HandedBy::Instance { .. } | HandedBy::Inherited { .. } => {
                if own("__construct").is_some_and(|method| method.full_range.contains(at)) {
                    return None;
                }
            }
        }

        Some(BuiltClass {
            class: fqn,
            first_method: TextSize::try_from(line).ok()?,
            constructor,
            handed_by,
        })
    }

    /// What the class's own factory does with the container, read off the statement it ends with.
    fn handed_by_own_factory(
        &self,
        method: &MemberData,
        fetch: &str,
        class: &Name,
    ) -> Option<HandedBy> {
        let open = self.current()?;
        let hir = open.hir();
        let container = hir
            .param(*hir.param_list(method.params).first()?)
            .name
            .clone();
        let statements = hir.stmt_list(hir.body(method.body?).statements);
        let StmtData::Return {
            value: Some(value),
            range: returned,
        } = hir.stmt(*statements.last()?)
        else {
            return None;
        };
        // One way out. A factory with an early return builds the class in a second place, and the
        // word is enough to refuse on: refusing over a comment costs an offer and nothing else.
        if self
            .text_in(method.full_range)?
            .match_indices("return")
            .count()
            != 1
        {
            return None;
        }
        match hir.expr(*value) {
            ExprData::New {
                class: target,
                args,
                range,
                ..
            } => {
                let built = self.class_of_target(range.start(), hir, *target)?;
                built
                    .as_str()
                    .eq_ignore_ascii_case(class.as_str())
                    .then(|| HandedBy::Arguments {
                        container,
                        fetch: fetch.into(),
                        call: *range,
                        arguments: hir
                            .expr_list(*args)
                            .iter()
                            .map(|&argument| hir.expr(argument).range())
                            .collect(),
                    })
            }
            ExprData::Variable { name, .. } if name.as_str() != "this" => {
                Some(HandedBy::Instance {
                    container,
                    fetch: fetch.into(),
                    instance: name.clone(),
                    returned: *returned,
                })
            }
            _ => None,
        }
    }

    fn handed_by_definition(&self, class: &Name) -> Option<HandedBy> {
        let (sites, rule) = self.definitions_naming(class.as_str())?;
        Some(HandedBy::Definition { sites, rule })
    }

    /// Every place a file defining services names `class`, and how such a file is read.
    #[allow(clippy::type_complexity)]
    pub fn definitions_naming(
        &self,
        class: &str,
    ) -> Option<(Vec<(Arc<std::path::Path>, TextRange)>, DefinitionFileRule)> {
        let rule = self.skeleton.returns().container_definitions().first()?;
        let sites: Vec<_> = self
            .skeleton
            .config_sites_naming(class)
            .filter(|site| {
                site.path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(&*rule.in_files))
            })
            .map(|site| (Arc::clone(&site.path), site.range))
            .collect();
        (!sites.is_empty()).then(|| (sites, rule.clone()))
    }

    /// Where the configuration names `class::method`, which something calls with arguments no PHP
    /// shows: a route's controller, a service's factory.
    pub fn configured_calls(&self, class: &str, method: &str) -> Vec<Arc<std::path::Path>> {
        self.skeleton
            .config_sites_calling(class, method)
            .map(|(site, _)| Arc::clone(&site.path))
            .collect()
    }
}
