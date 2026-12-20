//! What a property an access reaches for and its class does not declare would have to look like.
//!
//! The projection under the "Add property" fix, and the sibling of [`crate::missing_method`]: the
//! project's own class, static or not as the access is, private when the class reaches its own.
//!
//! # A type only where a write settles one
//!
//! An access that assigns says what the property holds there; one that reads says nothing. So the
//! type is the assigned value's, by the same rule a new method's parameter follows -- a single
//! class or one scalar kind -- and a read, or a value nothing settles, declares the property
//! untyped. Where it is written decides the rest. Written in the class's own constructor, it holds
//! that value from the moment the object exists, so the type is stated as it is. Written anywhere
//! else, it is unset until then, and a typed property read before its first write is an `Error`
//! (`must not be accessed before initialization`, on 8.5) where an untyped one is `null` -- so it is declared nullable with a `null` default, which is
//! what it holds until that write.
//!
//! Classes only: an enum may not declare a property, and a trait is half a class.

use phrost_model::{FileId, Name, TextRange, Visibility};
use phrost_sema::{ClassKind, MemberKind};

use crate::{
    references::{MemberAccess, MemberAccessOutcome},
    view::IndexView,
};

/// A property to add: see the module docs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MissingProperty {
    /// The file declaring the class.
    pub file: FileId,
    /// The class, fully qualified.
    pub class: Name,
    /// The whole class declaration, in [`Self::file`].
    pub class_range: TextRange,
    /// The class's name in its declaration, for an edit to check the file still says it there.
    pub class_name_range: TextRange,
    /// The class's last property, for the new one to follow. `None` when it declares none, and the
    /// new one goes first in the body.
    pub last_property: Option<TextRange>,
    /// The class's first member of any kind, for the indentation of a body with no property.
    pub first_member: Option<TextRange>,
    pub name: Name,
    pub is_static: bool,
    /// Private when the access is the class's own, public otherwise.
    pub visibility: Visibility,
    /// What follows the modifiers: `?Invoice $invoice = null`, `int $count`, `$notes`.
    pub declared: String,
}

impl IndexView<'_> {
    /// The property `access` reaches for, when it is one the project's own class does not
    /// declare. `None` for anything else -- see the module docs.
    pub fn missing_property(&self, access: &MemberAccess) -> Option<MissingProperty> {
        let MemberAccessOutcome::MissingMember { class } = &access.outcome else {
            return None;
        };
        if access.kind != MemberKind::Property || access.named || access.asked_if_set {
            return None;
        }
        let (location, members) = self.editable_class(class, &[ClassKind::Class])?;
        // A readonly class's properties must be typed, may not be static, and are written once
        // from inside the class -- an untyped or static declaration is a fatal error there
        // (`Readonly property A::$x must have type`, on 8.5), so nothing is offered.
        if self
            .skeleton
            .file(location.file)?
            .classes()
            .iter()
            .any(|declared| declared.fqn() == &location.fqn && declared.is_readonly())
        {
            return None;
        }
        let methods: Vec<TextRange> = members
            .iter()
            .filter(|(kind, _)| *kind == MemberKind::Method)
            .map(|(_, range)| *range)
            .collect();
        // A promoted parameter declares a property inside the constructor's signature, which is no
        // place to write another one after.
        let last_property = members
            .iter()
            .filter(|(kind, range)| {
                *kind == MemberKind::Property
                    && !methods.iter().any(|method| method.contains_range(*range))
            })
            .map(|(_, range)| *range)
            .max_by_key(|range| range.end());
        let first_member = members
            .iter()
            .map(|(_, range)| *range)
            .min_by_key(|range| range.start());

        let open = self.current()?;
        let hir = open.hir();
        let is_static = self.text_in(self.operator_of(access)?)? == "::";
        let here = self.enclosing_class(access.range.start());
        let own = here
            .as_ref()
            .is_some_and(|own| own.as_str().eq_ignore_ascii_case(class.as_str()));

        // The write at this access, or -- for the class's own property -- the first write to it
        // through `$this` anywhere in the file: a read beside a write in the same class says what
        // the property holds as well as the write does.
        let sites = phrost_body::assignment_sites(hir);
        let assigns = |site: &&phrost_body::AssignmentSite| {
            matches!(
                &site.target,
                phrost_body::AssignmentTarget::Property { name, .. }
                    | phrost_body::AssignmentTarget::StaticProperty { name, .. }
                    if name.as_str() == access.name.as_str()
            )
        };
        // Inside this class itself: another class in the file has a `$this` of its own, and so
        // does an anonymous class written inside this one.
        let through_this = |site: &&phrost_body::AssignmentSite| {
            if !self
                .enclosing_class(site.target_range.start())
                .is_some_and(|enclosing| enclosing.as_str().eq_ignore_ascii_case(class.as_str()))
            {
                return false;
            }
            let target = self.text_in(site.target_range).unwrap_or_default();
            let prefix = match is_static {
                true => ["self::", "static::"].as_slice(),
                false => ["$this->"].as_slice(),
            };
            prefix.iter().any(|prefix| {
                target
                    .get(..prefix.len())
                    .is_some_and(|written| written.eq_ignore_ascii_case(prefix))
            })
        };
        let written = sites
            .iter()
            .filter(assigns)
            .find(|site| site.target_range.end() == access.range.end())
            .or_else(|| match own {
                true => sites.iter().filter(assigns).find(through_this),
                false => None,
            });
        let hint = written.and_then(|site| {
            let path = site.value.as_ref()?;
            self.hint_of_value(hir, site.value_range.start(), path, class)
        });
        let in_constructor = own
            && !is_static
            && written.is_some_and(|site| Self::set_by_constructor(hir, site.target_range));
        let name = access.name.as_str();
        let declared = match hint {
            Some(hint) if in_constructor => match hint.nullable {
                true => format!("?{} ${name}", hint.ty),
                false => format!("{} ${name}", hint.ty),
            },
            Some(hint) => format!("?{} ${name} = null", hint.ty),
            None => format!("${name}"),
        };

        Some(MissingProperty {
            file: location.file,
            class: location.fqn.clone(),
            class_range: location.full_range,
            class_name_range: location.name_range,
            last_property,
            first_member,
            name: access.name.clone(),
            is_static,
            visibility: match own {
                true => Visibility::Private,
                false => Visibility::Public,
            },
            declared,
        })
    }

    /// Whether the write at `target` runs on every construction: a statement of its own at the
    /// top of the constructor's body, rather than inside a branch, a loop or a closure -- a write
    /// under `if ($b)` leaves the property unset on the other runs, and a typed property read
    /// unset is an `Error`.
    fn set_by_constructor(hir: &phrost_hir::FileHir, target: TextRange) -> bool {
        hir.classes()
            .flat_map(|(_, class)| hir.member_list(class.members).iter().copied())
            .map(|id| hir.member(id))
            .filter(|member| member.kind == phrost_hir::MemberKind::Method)
            .filter(|member| member.full_range.contains_range(target))
            .min_by_key(|member| member.full_range.len())
            .filter(|member| member.name.as_str().eq_ignore_ascii_case("__construct"))
            .and_then(|member| member.body)
            .is_some_and(|body| {
                hir.stmt_list(hir.body(body).statements)
                    .iter()
                    .map(|id| hir.stmt(*id))
                    .any(|stmt| {
                        matches!(stmt, phrost_hir::body::StmtData::Expr { range, .. }
                            if range.contains_range(target))
                            && !hir
                                .closures_around(target.start())
                                .any(|(_, closure)| stmt.range().contains_range(closure))
                    })
            })
    }
}
