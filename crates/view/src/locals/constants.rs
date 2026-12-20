//! What a global or namespaced constant holds, read off the value its declaration stored.
//!
//! Most values state a type outright and the index keeps that type. A value built from other
//! constants -- `define('HOUR_IN_SECONDS', 60 * MINUTE_IN_SECONDS)`, `const SEPARATOR =
//! DIRECTORY_SEPARATOR;` -- is kept as its parts, and settled here against the index it is asked
//! in: which declaration a name reaches is a fact about every file, and this is where every file is
//! known.

use phrost_hir::FileHir;
use phrost_index::constant::ConstantValue;
use phrost_model::TextSize;

use crate::{resolve::Held, view::IndexView};

/// How many constants deep a value is followed: `YEAR_IN_SECONDS` is four from a literal, and a
/// constant naming itself -- which is how the stubs write what the engine fills in -- must stop.
const CONSTANT_DEPTH: u8 = 8;

/// The most entries a table is read as a record of, key by key: the shape PHPStan keeps for a
/// constant array, and past it a dataset nobody reads by literal key.
const RECORD_ENTRIES: usize = 64;

impl IndexView<'_> {
    /// What the constant `fqn` holds, or `None` where nothing it is built from says.
    pub(crate) fn constant_held(&self, offset: TextSize, hir: &FileHir, fqn: &str) -> Option<Held> {
        self.constant_followed(offset, hir, fqn, CONSTANT_DEPTH)
    }

    fn constant_followed(
        &self,
        offset: TextSize,
        hir: &FileHir,
        fqn: &str,
        depth: u8,
    ) -> Option<Held> {
        let depth = depth.checked_sub(1)?;
        let value = self.constant_value(fqn)?;
        self.constant_part(offset, hir, value, None, depth)
    }

    /// One part of a value. `owner` is the class a class constant's value was declared in, which a
    /// `self::` or `static::` inside it means.
    fn constant_part(
        &self,
        offset: TextSize,
        hir: &FileHir,
        value: &ConstantValue,
        owner: Option<&str>,
        depth: u8,
    ) -> Option<Held> {
        match value {
            ConstantValue::Ty(ty) => Some(Held::Stored {
                ty: *ty,
                scope: None,
            }),
            // The first name PHP would find, and only that one: a namespaced constant that exists
            // and says nothing does not hand the question on to the global one it shadows.
            ConstantValue::Constant(names) => {
                let found = names
                    .iter()
                    .find(|name| self.constant_location(name.as_str()).is_some())?;
                self.constant_followed(offset, hir, found.as_str(), depth)
            }
            ConstantValue::Arithmetic(operator, operands) => {
                let left = self.constant_part(offset, hir, &operands[0], owner, depth)?;
                let right = self.constant_part(offset, hir, &operands[1], owner, depth)?;
                self.arithmetic_result(offset, hir, *operator, &left, &right)
            }
            ConstantValue::Bitwise(operands) => {
                let left = self.constant_part(offset, hir, &operands[0], owner, depth)?;
                let right = self.constant_part(offset, hir, &operands[1], owner, depth)?;
                self.bitwise_result(offset, hir, &left, &right)
            }
            ConstantValue::ClassConstant { class, name } => {
                let class = self.constant_class(*class, owner)?;
                self.class_constant_followed(offset, hir, class.as_str(), name.as_str(), depth)
            }
            ConstantValue::Table(entries) => self.table_held(offset, hir, entries, owner, depth),
        }
    }

    /// What a class's constant holds where its value is parts -- a table naming an enum's case,
    /// another class's constant -- read against the whole index; `None` where it is not parts.
    pub(crate) fn class_constant_parts_held(&self, class_fqn: &str, name: &str) -> Option<Held> {
        let hir = self.current()?.hir();
        let (owner, value) = self.class_constant_parts(class_fqn, name)?;
        self.constant_part(
            TextSize::default(),
            hir,
            value,
            Some(owner.as_str()),
            CONSTANT_DEPTH,
        )
    }

    /// The declaring class of `class_fqn::name` and the parts its value is, when it is parts.
    fn class_constant_parts(
        &self,
        class_fqn: &str,
        name: &str,
    ) -> Option<(phrost_model::Name, &ConstantValue)> {
        let declared =
            self.member_location(class_fqn, phrost_sema::MemberKind::ClassConstant, name)?;
        let owner = declared.container?;
        let value = self
            .skeleton
            .file(declared.file)?
            .class_constant_value(owner.as_str(), name)?;
        Some((owner, value))
    }

    /// A class's constant or an enum's case named inside a value: the case is an instance of its
    /// enum, a constant whose value is parts is followed one level down, and any other is what its
    /// declaration says.
    fn class_constant_followed(
        &self,
        offset: TextSize,
        hir: &FileHir,
        class: &str,
        name: &str,
        depth: u8,
    ) -> Option<Held> {
        let depth = depth.checked_sub(1)?;
        let table = self.members(class);
        if table
            .find(phrost_sema::MemberKind::EnumCase, name)
            .is_some()
        {
            return self.member_held_on(class, phrost_sema::MemberKind::EnumCase, name, None, &[]);
        }
        if let Some((owner, value)) = self.class_constant_parts(class, name) {
            return self.constant_part(offset, hir, value, Some(owner.as_str()), depth);
        }
        self.member_held_on(
            class,
            phrost_sema::MemberKind::ClassConstant,
            name,
            None,
            &[],
        )
    }

    /// The class a part names: written, or the declaring class for `self::` and `static::`, and its
    /// parent for `parent::`.
    fn constant_class(
        &self,
        class: phrost_ty::TypeId,
        owner: Option<&str>,
    ) -> Option<phrost_model::Name> {
        match self.skeleton.types().get(class) {
            phrost_ty::TypeRef::Named(named) => Some(named.clone()),
            phrost_ty::TypeRef::Relative(phrost_model::RelativeTy::Parent) => {
                self.class_header(owner?)?.extends.first().cloned()
            }
            phrost_ty::TypeRef::Relative(_) => self.members_owner(owner?),
            _ => None,
        }
    }

    /// A table: a record of what each key holds, or -- past [`RECORD_ENTRIES`], where a table is a
    /// dataset rather than something read by literal key -- an array of what any of them holds.
    fn table_held(
        &self,
        offset: TextSize,
        hir: &FileHir,
        entries: &[(phrost_model::Name, ConstantValue)],
        owner: Option<&str>,
        depth: u8,
    ) -> Option<Held> {
        let depth = depth.checked_sub(1)?;
        // A part nothing settles holds anything, which a record states rather than losing the row.
        let held = |value: &ConstantValue| {
            self.constant_part(offset, hir, value, owner, depth)
                .unwrap_or(Held::Builtin(phrost_model::BuiltinTy::Mixed))
        };
        if entries.len() <= RECORD_ENTRIES {
            let fields = entries
                .iter()
                .map(|(key, value)| (key.clone(), held(value)))
                .collect::<Box<[_]>>();
            return (!fields.is_empty()).then_some(Held::Record(fields));
        }
        let mut values: Vec<Held> = Vec::new();
        for (_, value) in entries {
            let one = held(value);
            if !values.contains(&one) {
                values.push(one);
            }
        }
        let value = IndexView::one_of(values);
        let list = entries
            .iter()
            .enumerate()
            .all(|(position, (key, _))| key.as_str() == position.to_string());
        if list {
            return Some(Held::ListOf(Box::new(value)));
        }
        let integer = |key: &phrost_model::Name| {
            key.as_str()
                .parse::<i64>()
                .is_ok_and(|number| number.to_string() == key.as_str())
        };
        let key = match (
            entries.iter().all(|(key, _)| integer(key)),
            entries.iter().any(|(key, _)| integer(key)),
        ) {
            (true, _) => Held::Builtin(phrost_model::BuiltinTy::Int),
            (false, false) => Held::Builtin(phrost_model::BuiltinTy::String),
            (false, true) => IndexView::one_of(vec![
                Held::Builtin(phrost_model::BuiltinTy::Int),
                Held::Builtin(phrost_model::BuiltinTy::String),
            ]),
        };
        Some(Held::MapOf {
            key: Box::new(key),
            value: Box::new(value),
        })
    }
}
