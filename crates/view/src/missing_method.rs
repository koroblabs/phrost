//! What a method a call reaches for and its class does not declare would have to look like.
//!
//! The projection under the "Add method" fix: `undefined-method` says the name is not there, and
//! this says where it would go and what it would take -- the class's own file, after its last
//! member, static or not as the call is, and a parameter for each argument the call passes.
//!
//! # Only what the call proves
//!
//! A parameter's native type is written only where the argument's type settles one a runtime
//! check would accept from every caller written like this one: a single class, or one scalar kind,
//! nullable when null can arrive. Anything wider -- a union of kinds, a shape, `mixed`, a type
//! nothing knows -- leaves the parameter untyped, because a guessed hint is a `TypeError` waiting
//! for the second caller, while an untyped parameter is only a parameter somebody has yet to type.
//! No return type for the same reason: the call says what it does with the answer, not what the
//! answer is.
//!
//! # Whose class
//!
//! The project's own classes and enums. A dependency's class is not the project's to edit, an
//! interface would oblige every implementer at once, and a trait is half a class whose other half
//! is elsewhere.

use phrost_model::{BuiltinTy, FileId, Name, SourceOrigin, TextRange, TextSize, Visibility};
use phrost_sema::{ClassKind, MemberKind};

use crate::{
    references::{MemberAccess, MemberAccessOutcome, SentinelReach},
    view::IndexView,
};

/// A method to add: see the module docs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MissingMethod {
    /// The file declaring the class.
    pub file: FileId,
    /// The class, fully qualified.
    pub class: Name,
    /// The whole class declaration, in [`Self::file`]: its closing brace is the last `}` in it.
    pub class_range: TextRange,
    /// The class's name in its declaration, for an edit to check the file still says it there.
    pub class_name_range: TextRange,
    /// The class's last own member, in [`Self::file`], for a method to go after. `None` for a
    /// body with nothing in it.
    pub last_member: Option<TextRange>,
    pub name: Name,
    pub is_static: bool,
    /// Private when the call is the class's own, public otherwise.
    pub visibility: Visibility,
    /// Each parameter as it is to be written: `?Invoice $invoice`, `$arg2`, `...$rest`.
    pub parameters: Vec<String>,
}

/// What a native type can say of one value.
pub(crate) enum ValueHint {
    Class(Name),
    Kind(&'static str),
}

/// A native type as a declaration would write it, with the `?` kept apart.
pub(crate) struct WrittenHint {
    pub(crate) ty: String,
    pub(crate) nullable: bool,
}

impl IndexView<'_> {
    /// The method `access` reaches for, when it is a call to a method the project's own class does
    /// not declare. `None` for anything else -- see the module docs.
    pub fn missing_method(&self, access: &MemberAccess) -> Option<MissingMethod> {
        let MemberAccessOutcome::MissingMember { class } = &access.outcome else {
            return None;
        };
        if access.kind != MemberKind::Method || access.named {
            return None;
        }
        let (location, members) =
            self.editable_class(class, &[ClassKind::Class, ClassKind::Enum])?;
        let last_member = members
            .iter()
            .map(|(_, range)| *range)
            .max_by_key(|range| range.end());

        let open = self.current()?;
        let hir = open.hir();
        let calls = self.file_calls();
        let call = calls
            .iter()
            .find(|call| call.callee_range == access.range)?;

        let operator = self.operator_of(access)?;
        let receiver = self.text_in(access.receiver_range)?;
        let is_static = match self.text_in(operator)? {
            "::" => match receiver.to_ascii_lowercase().as_str() {
                // Inside an instance method these reach `$this`'s own class, and a method written
                // for them is one more instance method; from a static one there is no `$this`.
                "self" | "static" | "parent" => {
                    Self::in_static_method(hir, access.range.start()).unwrap_or(true)
                }
                _ => true,
            },
            _ => false,
        };
        let here = self.enclosing_class(access.range.start());
        let visibility = match here.as_ref() {
            Some(own) if own.as_str().eq_ignore_ascii_case(class.as_str()) => Visibility::Private,
            _ => Visibility::Public,
        };

        let mut parameters: Vec<String> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for (index, argument) in call.arguments.iter().enumerate() {
            let written = self.text_in(argument.range).unwrap_or_default();
            let base = argument
                .name
                .as_ref()
                .map(|name| name.as_str().to_owned())
                .or_else(|| Self::name_written(written))
                .unwrap_or_else(|| format!("arg{}", index + 1));
            let mut name = base.clone();
            let mut again = 2;
            while names.iter().any(|taken| taken.eq_ignore_ascii_case(&name)) {
                name = format!("{base}{again}");
                again += 1;
            }
            names.push(name.clone());
            if argument.spread {
                parameters.push(format!("...${name}"));
                // Nothing may follow a variadic parameter.
                break;
            }
            let hint = self.hint_for(hir, argument, class);
            parameters.push(match hint {
                Some(hint) => format!("{hint} ${name}"),
                None => format!("${name}"),
            });
        }

        Some(MissingMethod {
            file: location.file,
            class: location.fqn.clone(),
            class_range: location.full_range,
            class_name_range: location.name_range,
            last_member,
            name: access.name.clone(),
            is_static,
            visibility,
            parameters,
        })
    }

    /// Whether there is no `$this` at `offset` because the method around it is static, or a
    /// `static` closure is -- `self::m()` inside `static fn () => ...` in an instance method is a
    /// static call, and an instance `m` would fail there with `Non-static method ... cannot be
    /// called statically` (measured on PHP 8.5). `None` outside any method.
    fn in_static_method(hir: &phrost_hir::FileHir, offset: TextSize) -> Option<bool> {
        if hir.closures_around(offset).any(|(kind, _)| {
            matches!(
                kind,
                phrost_hir::body::ClosureKind::StaticClosure
                    | phrost_hir::body::ClosureKind::StaticArrowFunction
            )
        }) {
            return Some(true);
        }
        hir.classes()
            .flat_map(|(_, class)| hir.member_list(class.members).iter().copied())
            .map(|id| hir.member(id))
            .filter(|member| member.kind == phrost_hir::MemberKind::Method)
            .filter(|member| member.full_range.contains(offset))
            .min_by_key(|member| member.full_range.len())
            .map(|member| member.modifiers.is_static())
    }

    /// A parameter name the argument already spells: `$invoice`, or the last name in
    /// `$this->invoice` / `$order->invoice`.
    pub(crate) fn name_written(written: &str) -> Option<String> {
        let tail = match written.rfind("->") {
            Some(at) => &written[at + 2..],
            None => written.strip_prefix('$')?,
        };
        let is_name = tail
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && tail
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        // `$this`, and the superglobals: PHP refuses each as a parameter's name (`Cannot
        // re-assign auto-global variable _POST`, on 8.5).
        const REFUSED: [&str; 10] = [
            "this", "GLOBALS", "_SERVER", "_GET", "_POST", "_FILES", "_COOKIE", "_SESSION",
            "_REQUEST", "_ENV",
        ];
        (is_name && !REFUSED.contains(&tail)).then(|| tail.to_owned())
    }

    /// The native type a parameter can declare for what `argument` passes, written as it has to
    /// appear in `class`'s file. See the module docs for when there is none.
    fn hint_for(
        &self,
        hir: &phrost_hir::FileHir,
        argument: &phrost_body::ArgumentSite,
        class: &Name,
    ) -> Option<String> {
        let path = phrost_body::value_path_of(hir, argument.value)?;
        let hint = self.hint_of_value(hir, argument.range.start(), &path, class)?;
        Some(match hint.nullable {
            true => format!("?{}", hint.ty),
            false => hint.ty,
        })
    }

    /// A project's own class of one of `kinds`, with its own members' kinds and whole ranges in its
    /// file -- what a declaration added to it is placed among. `None` for a dependency's class, or
    /// one of another kind.
    pub(crate) fn editable_class(
        &self,
        class: &Name,
        kinds: &[ClassKind],
    ) -> Option<(crate::SymbolLocation, Vec<(MemberKind, TextRange)>)> {
        if !kinds.contains(&self.class_kind(class.as_str())?) {
            return None;
        }
        let location = self.class_location(class.as_str())?;
        let file = self.skeleton.file(location.file)?;
        if !matches!(file.origin(), SourceOrigin::User) {
            return None;
        }
        let members = file
            .classes()
            .iter()
            .find(|declared| declared.fqn() == &location.fqn)?
            .members()
            .iter()
            .filter(|member| !member.from_docblock)
            .filter(|member| location.full_range.contains_range(member.full_range))
            .map(|member| (member.kind, member.full_range))
            .collect();
        Some((location, members))
    }

    /// The native type a declaration in `class`'s file can state for the value `path` holds at
    /// `at`: a single class or one scalar kind, and whether null can arrive besides. `None` for
    /// anything wider -- see the module docs.
    pub(crate) fn hint_of_value(
        &self,
        hir: &phrost_hir::FileHir,
        at: TextSize,
        path: &phrost_body::ValuePath,
        class: &Name,
    ) -> Option<WrittenHint> {
        let (hint, nullable) = self.hint_held_by(hir, at, path)?;
        let ty = match hint {
            ValueHint::Class(one) if one.as_str().eq_ignore_ascii_case(class.as_str()) => {
                "self".to_owned()
            }
            ValueHint::Class(one) => self.class_written_for(&one, class),
            ValueHint::Kind(kind) => kind.to_owned(),
        };
        Some(WrittenHint { ty, nullable })
    }

    /// The same before it is written anywhere, and whether null can arrive besides.
    pub(crate) fn hint_held_by(
        &self,
        hir: &phrost_hir::FileHir,
        at: TextSize,
        path: &phrost_body::ValuePath,
    ) -> Option<(ValueHint, bool)> {
        let held = self.resolve_path(at, hir, path, crate::view::FOLLOW_LIMIT)?;
        let nullable = self.null_reach_of(hir, &held) != SentinelReach::Impossible;
        let held = match nullable {
            true => self.without_null(held)?,
            false => held,
        };
        if self.false_reach_of(hir, &held) != SentinelReach::Impossible {
            return None;
        }
        let named = match self.union_of_held(at, hir, &held).as_slice() {
            [] => self.class_of_held(at, hir, &held),
            [one] => Some(one.clone()),
            _ => return None,
        };
        let hint = match named {
            // `Held` carries no anchor for an anonymous class's name, and nothing can declare one.
            Some(one) if crate::is_anonymous_class_name(one.as_str()) => return None,
            Some(one) => ValueHint::Class(one),
            None => ValueHint::Kind(match self.kind_of_held(hir, &held)? {
                BuiltinTy::Int => "int",
                BuiltinTy::Float => "float",
                BuiltinTy::String => "string",
                BuiltinTy::Bool | BuiltinTy::True | BuiltinTy::False => "bool",
                BuiltinTy::Array => "array",
                _ => return None,
            }),
        };
        Some((hint, nullable))
    }

    /// `named` as a declaration in `class`'s file writes it: short within one namespace, rooted
    /// otherwise -- a rooted name needs no import -- and rooted too where that file imports
    /// another class under the same short name, which the short one would then mean.
    fn class_written_for(&self, named: &Name, class: &Name) -> String {
        let namespace = |fqn: &str| fqn.rsplit_once('\\').map_or("", |(ns, _)| ns).to_owned();
        let named = named.as_str().trim_start_matches('\\');
        let short = phrost_model::short_name(named);
        let shadowed = self.class_location(class.as_str()).is_none_or(|location| {
            self.skeleton.file(location.file).is_none_or(|file| {
                file.scope()
                    .scope_at(location.name_range.start())
                    .imports()
                    .lookup(phrost_hir::ImportKind::ClassLike, short)
                    .is_some()
            })
        });
        match !shadowed && namespace(named).eq_ignore_ascii_case(&namespace(class.as_str())) {
            true => short.to_owned(),
            false => format!("\\{named}"),
        }
    }
}
