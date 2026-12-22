//! What a body reaches that the code around a call may not be allowed to.

use phrost_hir::FileHir;
use phrost_model::{Name, TextRange, Visibility};

use super::Hidden;
use crate::{MemberAccessOutcome, MemberKind, view::IndexView};

impl IndexView<'_> {
    /// The member in `body` that the fewest places can reach, unless everybody can reach them all.
    ///
    /// A property everybody may read is one of them where the body writes it and its declaration
    /// says who may: `private(set)`, or `readonly`.
    pub(super) fn first_hidden(
        &self,
        hir: &FileHir,
        body: TextRange,
        container: Option<&Name>,
        passed_by_reference: &[TextRange],
    ) -> Option<Hidden> {
        let mut written = phrost_body::properties_written_in(hir, body);
        written.extend(passed_by_reference);
        let reached = self
            .member_accesses_in(body)
            .into_iter()
            .filter_map(|access| {
                let MemberAccessOutcome::Resolved { class } = &access.outcome else {
                    return None;
                };
                let is_written = access.kind == MemberKind::Property
                    && written.iter().any(|at| at.end() == access.range.end());
                let (visibility, only_written) = self.hidden_as(
                    class.as_str(),
                    access.kind,
                    access.name.as_str(),
                    is_written,
                )?;
                Some(Hidden {
                    name: access.name,
                    visibility,
                    only_written,
                })
            });
        // `new self()` past a constructor only the class itself may call.
        let built = container.and_then(|class| {
            let code = self.text_in(body)?;
            code.contains("new ").then_some(())?;
            let (visibility, only_written) =
                self.hidden_as(class.as_str(), MemberKind::Method, "__construct", false)?;
            Some(Hidden {
                name: Name::clone(class),
                visibility,
                only_written,
            })
        });
        reached
            .chain(built)
            .max_by_key(|hidden| hidden.visibility == Visibility::Private)
    }

    /// How far a member is hidden, and whether it is only from being written.
    fn hidden_as(
        &self,
        class: &str,
        kind: MemberKind,
        name: &str,
        is_written: bool,
    ) -> Option<(Visibility, bool)> {
        let location = self.member_location(class, kind, name)?;
        let modifiers = location.member_modifiers?;
        let is_readonly = || {
            modifiers.is_readonly
                || self
                    .class_header(location.container.as_ref().map_or(class, Name::as_str))
                    .is_some_and(|header| header.is_readonly)
        };
        let how = match is_written {
            true if is_readonly() => Visibility::Private,
            true => modifiers.set_visibility.unwrap_or(modifiers.visibility),
            false => modifiers.visibility,
        };
        (how != Visibility::Public).then_some((how, modifiers.visibility == Visibility::Public))
    }
}
