//! What a class constant or an enum case an access reaches for and nobody declares would be.
//!
//! The projection under the "Add constant" and "Add case" fixes, and the sibling of
//! [`crate::missing_property`]: the project's own class or enum. On an enum the missing name is
//! read as a case, which is what a name reached there nearly always is.
//!
//! The value is not decided here. A case's follows from how the other cases are backed, and that
//! is read off the text of the file the edit goes into.

use phrost_model::{BuiltinTy, FileId, Name, TextRange, Visibility};
use phrost_sema::{ClassKind, MemberKind};

use crate::{
    references::{MemberAccess, MemberAccessOutcome},
    view::IndexView,
};

/// A constant or a case to add: see the module docs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MissingConstant {
    /// The file declaring the class.
    pub file: FileId,
    /// The class, fully qualified.
    pub class: Name,
    /// The whole class declaration, in [`Self::file`].
    pub class_range: TextRange,
    /// The class's name in its declaration, for an edit to check the file still says it there.
    pub class_name_range: TextRange,
    pub name: Name,
    pub declaration: MissingDeclaration,
    /// The last declaration of the same kind, for the new one to follow.
    pub last: Option<TextRange>,
    /// The class's first member of any kind, for the indentation of a body with no such member.
    pub first_member: Option<TextRange>,
}

/// Which of the two is missing.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MissingDeclaration {
    /// Private when the access is the class's own, protected when a subclass answers it, public
    /// otherwise.
    Constant { visibility: Visibility },
    Case {
        /// `None` for a pure enum.
        backing: Option<CaseBacking>,
        /// The cases there are: each name, and what stands after it in its declaration.
        cases: Vec<(Name, TextRange)>,
    },
}

/// What a backed enum's cases hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaseBacking {
    Int,
    String,
}

impl IndexView<'_> {
    /// The constant or case `access` reaches for, when it is one the project's own class or enum
    /// does not declare.
    pub fn missing_constant(&self, access: &MemberAccess) -> Option<MissingConstant> {
        let MemberAccessOutcome::MissingMember { class } = &access.outcome else {
            return None;
        };
        if access.kind != MemberKind::ClassConstant && access.kind != MemberKind::EnumCase {
            return None;
        }
        let (location, members) =
            self.editable_class(class, &[ClassKind::Class, ClassKind::Enum])?;
        let file = self.skeleton.file(location.file)?;
        let declared = file
            .classes()
            .iter()
            .find(|declared| declared.fqn() == &location.fqn)?;
        let (declaration, sibling) = if self.class_kind(class.as_str())? == ClassKind::Enum {
            let backing = match declared.enum_backing() {
                None => None,
                Some(ty) => Some(match self.skeleton.types().get(ty) {
                    phrost_ty::TypeRef::Builtin(BuiltinTy::Int) => CaseBacking::Int,
                    phrost_ty::TypeRef::Builtin(BuiltinTy::String) => CaseBacking::String,
                    _ => return None,
                }),
            };
            let cases = self
                .members(class.as_str())
                .members()
                .iter()
                .filter(|member| member.row.kind == MemberKind::EnumCase)
                .map(|member| {
                    let case = self.member_location(
                        class.as_str(),
                        MemberKind::EnumCase,
                        member.name.as_str(),
                    )?;
                    let after = TextRange::new(case.name_range.end(), case.full_range.end());
                    Some((member.name.clone(), after))
                })
                .collect::<Option<Vec<_>>>()?;
            (
                MissingDeclaration::Case { backing, cases },
                MemberKind::EnumCase,
            )
        } else {
            let own = self
                .enclosing_class(access.range.start())
                .is_some_and(|own| own.as_str().eq_ignore_ascii_case(class.as_str()));
            // `static::X` is looked up on the class that was called, and a private constant of this
            // one is an error there: `Undefined constant B::X`.
            let late = !declared.is_final()
                && self
                    .text_in(access.receiver_range)
                    .is_some_and(|written| written.eq_ignore_ascii_case("static"));
            let visibility = match (own, late) {
                (true, true) => Visibility::Protected,
                (true, false) => Visibility::Private,
                (false, _) => Visibility::Public,
            };
            (
                MissingDeclaration::Constant { visibility },
                MemberKind::ClassConstant,
            )
        };

        Some(MissingConstant {
            file: location.file,
            class: location.fqn.clone(),
            class_range: location.full_range,
            class_name_range: location.name_range,
            name: access.name.clone(),
            declaration,
            last: members
                .iter()
                .filter(|(kind, _)| *kind == sibling)
                .map(|(_, range)| *range)
                .max_by_key(|range| range.end()),
            first_member: members
                .iter()
                .map(|(_, range)| *range)
                .min_by_key(|range| range.start()),
        })
    }
}
