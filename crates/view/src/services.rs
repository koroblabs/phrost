//! Which service of the container a name in the code is about.
//!
//! The first half of handing a class what it needs: a person writes `$this->entityTypeManager`
//! before anything declares it, or fetches `\Drupal::service('...')` where the class could have
//! been handed it, and the project's own configuration says what either one is. Which catalogs hold
//! services, and which calls reach into the container, are the framework's to say -- see
//! `ContainerRule`.
//!
//! # A name is matched whole, never by likeness
//!
//! Three ways a service is called in PHP, in the order they are believed: its id in camel case
//! (`entity_type.manager` is `$entityTypeManager`), its class (`Drupal\shop\Till` is `$till`), and
//! the end of its id (`shop.price_list` is `$priceList`). The last is a coincidence more often than
//! not for a word every module uses -- a checkout has dozens of ids ending in `.manager` -- so it
//! is believed only where few enough services share it to read in a menu.

use phrost_hir::body::ExprData;
use phrost_model::{Name, TextRange, short_name};
use phrost_sema::{ClassKind, MemberKind};

use crate::{
    references::{MemberAccess, MemberAccessOutcome},
    resolve::HIERARCHY_DEPTH,
    view::IndexView,
};

/// How many services one name may be about and still be offered.
const MOST: usize = 3;

/// A service a class could be handed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Service {
    pub id: Box<str>,
    /// The type a constructor asks for it by: the interface the service's class is written against
    /// when there is one named after it, and the class otherwise.
    pub handed_as: Name,
    /// Whether the id is a class name, which code may write as `Till::class`.
    pub id_is_class: bool,
}

/// A fetch from the container that could be a property instead.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FetchedService {
    /// The whole call.
    pub range: TextRange,
    pub service: Service,
    /// What the property holding it is called.
    ///
    /// A `String` for the reason `ContainerReach::built` is one: this projection cannot intern.
    pub property: String,
}

impl IndexView<'_> {
    /// The property of its own class `access` reads and nothing declares, when a service is called
    /// that -- with the services, the likeliest first.
    ///
    /// A read alone. A write is somebody declaring the property by hand, and a constructor is
    /// already being written.
    pub fn services_missing_at(&self, access: &MemberAccess) -> Vec<Service> {
        if self.skeleton.returns().container_factories().is_empty() {
            return Vec::new();
        }
        let MemberAccessOutcome::MissingMember { class } = &access.outcome else {
            return Vec::new();
        };
        let through_this = self
            .text_in(access.receiver_range)
            .is_some_and(|receiver| receiver.eq_ignore_ascii_case("$this"));
        if access.kind != MemberKind::Property
            || access.named
            || access.asked_if_set
            || !through_this
        {
            return Vec::new();
        }
        let own = self
            .enclosing_class(access.range.start())
            .is_some_and(|here| here.as_str().eq_ignore_ascii_case(class.as_str()));
        let Some(open) = self.current().filter(|_| own) else {
            return Vec::new();
        };
        let written = phrost_body::assignment_sites(open.hir())
            .iter()
            .any(|site| site.target_range.end() == access.range.end());
        if written {
            return Vec::new();
        }
        self.services_called(access.name.as_str(), None)
    }

    /// The service the static call at `access` fetches from the container, inside a class the
    /// container builds.
    pub fn service_fetched_at(&self, access: &MemberAccess) -> Option<FetchedService> {
        if access.kind != MemberKind::Method {
            return None;
        }
        let reach = self
            .container_reaches()
            .into_iter()
            .find(|reach| reach.range.contains_range(access.range))?;
        let open = self.current()?;
        let hir = open.hir();
        let mut arguments = None;
        phrost_body::visit_every_expression(hir, &mut |hir, expr| {
            if let ExprData::StaticCall { args, range, .. } = hir.expr(expr)
                && *range == reach.range
            {
                arguments = Some(
                    hir.expr_list(*args)
                        .iter()
                        .map(|&argument| hir.expr(argument).range())
                        .collect::<Vec<_>>(),
                );
            }
        });
        let contracts = self.skeleton.returns();
        match arguments?.as_slice() {
            // `\Drupal::currentUser()`: the accessor is named after the service it hands out, and
            // what it declares it returns has to be what that service is.
            [] => {
                let returned = self
                    .member_held_on(
                        reach.class.as_str(),
                        MemberKind::Method,
                        reach.method.as_str(),
                        None,
                        &[],
                    )
                    .and_then(|held| self.class_of_held(reach.range.start(), hir, &held))?;
                let service = self
                    .services_called(reach.method.as_str(), Some(&returned))
                    .into_iter()
                    .next()?;
                Some(FetchedService {
                    range: reach.range,
                    service,
                    property: reach.method.as_str().to_owned(),
                })
            }
            // `\Drupal::service('shop.till')`: a key of the catalog, by the binding that says so.
            [id] => {
                let used = self.catalog_use_at(id.start() + phrost_model::TextSize::from(1))?;
                if !used.known || !contracts.is_container_catalog(&used.catalog) {
                    return None;
                }
                let class = contracts.catalog_class(&used.catalog, &used.key)?;
                let service = self.service_of(&used.key, class)?;
                let short = short_name(service.handed_as.as_str());
                let property = Self::lower_first(short.strip_suffix("Interface").unwrap_or(short));
                Some(FetchedService {
                    range: reach.range,
                    service,
                    property,
                })
            }
            _ => None,
        }
    }

    /// Whether the class at `access` already holds `service` in its own `property`; `None` when a
    /// property of that name is there and holds something else, or is somebody else's.
    pub fn holds_service(&self, class: &Name, property: &str, service: &Service) -> Option<bool> {
        let table = self.members(class.as_str());
        let Some(member) = table.find(MemberKind::Property, property) else {
            return Some(false);
        };
        // An inherited one is not proof that anything filled it: Drupal's `ControllerBase` declares
        // `$entityTypeManager` and leaves it null until its own accessor is asked.
        if member.provenance != phrost_sema::MemberProvenance::Own {
            return None;
        }
        let open = self.current()?;
        let held = self
            .member_held_on(class.as_str(), MemberKind::Property, property, None, &[])
            .and_then(|held| {
                self.class_of_held(phrost_model::TextSize::from(0), open.hir(), &held)
            })?;
        self.is_or_descends(held.as_str(), service.handed_as.as_str())
            .then_some(true)
    }

    /// The services a PHP name is about, the likeliest first -- see the module docs.
    ///
    /// `known_as` is the type the name is already declared to be, which the service has to be.
    fn services_called(&self, name: &str, known_as: Option<&Name>) -> Vec<Service> {
        let mut found: Vec<(Match, &str, &str)> = self
            .skeleton
            .returns()
            .container_services()
            .filter_map(|(id, class)| Some((Match::of(name, id, class)?, id, class)))
            .filter(|(_, _, class)| {
                known_as.is_none_or(|known| self.is_or_descends(class, known.as_str()))
            })
            .collect();
        // One class registered twice is one service to whoever asks for it by type: the id with the
        // dots in it is the one people write, and the class-named one is its alias.
        found.sort_unstable_by_key(|&(how, id, _)| (how, id.contains('\\'), id.len(), id));
        let mut seen: Vec<&str> = Vec::new();
        found.retain(|(_, _, class)| {
            let new = !seen.iter().any(|before| before.eq_ignore_ascii_case(class));
            seen.push(class);
            new
        });
        let best = match found.first() {
            Some((best, ..)) => *best,
            None => return Vec::new(),
        };
        found.retain(|(how, ..)| *how == best);
        if found.len() > MOST {
            return Vec::new();
        }
        found
            .into_iter()
            .filter_map(|(_, id, class)| self.service_of(id, class))
            .collect()
    }

    /// `None` when the class is not one the index has: the type hint would name nothing.
    fn service_of(&self, id: &str, class: &str) -> Option<Service> {
        Some(Service {
            id: id.into(),
            handed_as: self.handed_as(class)?,
            id_is_class: id.contains('\\'),
        })
    }

    /// The type to ask for `class` by: `EntityTypeManagerInterface` for `EntityTypeManager`, by the
    /// interface it really implements and never by the name alone.
    fn handed_as(&self, class: &str) -> Option<Name> {
        let header = self.class_header(class)?;
        if header.kind == ClassKind::Interface {
            return Some(header.fqn);
        }
        let wanted = format!("{}Interface", short_name(header.fqn.as_str()));
        let mut above = vec![header.fqn.clone()];
        for _ in 0..HIERARCHY_DEPTH {
            let mut next = Vec::new();
            for name in &above {
                let Some(header) = self.class_header(name.as_str()) else {
                    continue;
                };
                for interface in header.implements.iter().chain(&header.extends) {
                    if short_name(interface.as_str()).eq_ignore_ascii_case(&wanted)
                        && self.class_kind(interface.as_str()) == Some(ClassKind::Interface)
                    {
                        return Some(interface.clone());
                    }
                    next.push(interface.clone());
                }
            }
            if next.is_empty() {
                break;
            }
            above = next;
        }
        Some(header.fqn)
    }

    fn lower_first(word: &str) -> String {
        // `PDFRenderer` is `$pdfRenderer`: a run of capitals is one word, whose last letter opens
        // the next one.
        let capitals = word.chars().take_while(char::is_ascii_uppercase).count();
        let lowered = match capitals {
            0 | 1 => 1,
            run if run == word.len() => run,
            run => run - 1,
        };
        word.char_indices()
            .map(|(at, ch)| match at < lowered {
                true => ch.to_ascii_lowercase(),
                false => ch,
            })
            .collect()
    }
}

/// How a service came to be what a name is about, the most believable first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Match {
    Id,
    Class,
    EndOfId,
}

impl Match {
    fn of(name: &str, id: &str, class: &str) -> Option<Self> {
        if Self::spells(name, id) {
            return Some(Self::Id);
        }
        let short = short_name(class);
        if short.eq_ignore_ascii_case(name)
            || short
                .strip_suffix("Interface")
                .is_some_and(|short| short.eq_ignore_ascii_case(name))
        {
            return Some(Self::Class);
        }
        id.match_indices('.')
            .any(|(dot, _)| Self::spells(name, &id[dot + 1..]))
            .then_some(Self::EndOfId)
    }

    /// Whether `name` is `id` in camel case: the same letters, with what separates its words left
    /// out.
    fn spells(name: &str, id: &str) -> bool {
        id.bytes()
            .filter(|byte| !matches!(byte, b'.' | b'_' | b'-'))
            .map(|byte| byte.to_ascii_lowercase())
            .eq(name.bytes().map(|byte| byte.to_ascii_lowercase()))
    }
}
