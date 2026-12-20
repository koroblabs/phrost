use phrost_defmap::{DeclarationSource, FileScope};
use phrost_hir::{ConstantValueData, FileHir, ImportKind, body::ArithmeticOp};
use phrost_model::{Interner, Name};
use phrost_ty::{TypeId, TypeTable};

use crate::types::TypeLowerer;

/// What one global or namespaced constant's value states, as the file declared it.
///
/// For a constant whose value the syntax settles -- `const LIMIT = 5`, `define('ABSPATH',
/// __DIR__ . '/')` -- and for one whose value is built from other constants, which only the whole
/// index can settle. The name and every range live on the declared symbol, for the reason
/// [`FunctionRow`](crate::FunctionRow) gives.
///
/// Stored, because the value is text in whichever file declares the constant and a closed file has
/// none: reading it back at the use would be the disk read §1.2 refuses.
#[derive(Debug)]
pub struct ConstantRow {
    /// Index into the file's declared symbols, the identity the catalog hands out. Zero for a
    /// class's constant, which [`Self::member`] names instead.
    pub(crate) symbol: u32,
    /// The declaring class, fully qualified, and the constant's name -- for a class's constant,
    /// stored only where its value is parts no single file can settle: `const MAP = ['a' =>
    /// [Status::Draft]]`, `const LIMIT = Other::MAX`. Every other class constant's type is its
    /// member row's.
    pub(crate) member: Option<(Name, Name)>,
    pub(crate) value: ConstantValue,
}

/// How deep a stored value may nest. The cache reader refuses anything deeper -- a corrupt length
/// must become a rebuild, not a blown stack -- so a value past it is not stored at all: written and
/// refused on read, one `self::A | ... | self::Z` of sixty-five flags would turn every warm start
/// cold. Not stored is the not-found every reader already handles.
pub(crate) const CONSTANT_VALUE_DEPTH: u8 = 64;

/// What a constant's value states: a type, or the parts one is read off.
///
/// The parts are resolved as far as one file can take them -- a written name to the
/// fully-qualified ones PHP would try -- and no further, because which declaration a name reaches is
/// a question about every file and is asked where the type is wanted. See
/// [`ConstantValueData`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ConstantValue {
    /// What the syntax settled.
    Ty(TypeId),
    /// Another constant: the names PHP would try, in its order -- the current namespace, then the
    /// global one for an unqualified name.
    Constant(Box<[Name]>),
    Arithmetic(ArithmeticOp, Box<[ConstantValue; 2]>),
    /// `&`, `|`, `^`, and `~x` as `x & x`.
    Bitwise(Box<[ConstantValue; 2]>),
    /// A class's constant or an enum's case: the class as a type -- named, or relative to the class
    /// the value is read through -- and the constant's name.
    ClassConstant {
        class: TypeId,
        name: Name,
    },
    /// An array, each value under the key PHP files it under.
    Table(Box<[(Name, ConstantValue)]>),
}

impl ConstantRow {
    pub fn symbol(&self) -> u32 {
        self.symbol
    }

    pub fn value(&self) -> &ConstantValue {
        &self.value
    }

    /// The declaring class and the name, for a class's constant.
    pub fn member(&self) -> Option<(&Name, &Name)> {
        self.member.as_ref().map(|(owner, name)| (owner, name))
    }

    /// One row per declared constant whose value names a type or is built from parts that may.
    pub(crate) fn collect(
        interner: &mut Interner,
        types: &mut TypeTable,
        scope: &FileScope,
        hir: &FileHir,
    ) -> Box<[ConstantRow]> {
        scope
            .symbols()
            .iter()
            .enumerate()
            .filter_map(|(index, symbol)| {
                let DeclarationSource::Constant(id) = symbol.source else {
                    return None;
                };
                let data = hir.constant(id);
                let mut lower = TypeLowerer {
                    hir,
                    namespace: scope.scope_of(data.namespace),
                    interner,
                    types,
                };
                let value = match (data.ty, &data.value) {
                    (Some(written), _) => ConstantValue::Ty(lower.lower(written)),
                    (None, Some(parts)) => ConstantValue::of(parts, scope, &mut lower),
                    (None, None) => return None,
                };
                if value.depth() > CONSTANT_VALUE_DEPTH {
                    return None;
                }
                Some(ConstantRow {
                    symbol: u32::try_from(index).expect("fewer than 4G symbols in one file"),
                    member: None,
                    value,
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .chain(Self::of_members(interner, types, scope, hir))
            .collect()
    }

    /// One row per class constant whose value is parts: see [`Self::member`].
    fn of_members(
        interner: &mut Interner,
        types: &mut TypeTable,
        scope: &FileScope,
        hir: &FileHir,
    ) -> Vec<ConstantRow> {
        let mut found = Vec::new();
        for (id, class) in hir.classes() {
            let owner = scope
                .symbol_of(DeclarationSource::Class(id))
                .map_or_else(|| class.name.clone(), |symbol| symbol.fqn.clone());
            for &member in hir.member_list(class.members) {
                let Some(parts) = hir.member_value(member) else {
                    continue;
                };
                let mut lower = TypeLowerer {
                    hir,
                    namespace: scope.scope_of(class.namespace),
                    interner,
                    types,
                };
                let value = ConstantValue::of(parts, scope, &mut lower);
                if value.depth() > CONSTANT_VALUE_DEPTH {
                    continue;
                }
                found.push(ConstantRow {
                    symbol: 0,
                    member: Some((owner.clone(), hir.member(member).name.clone())),
                    value,
                });
            }
        }
        found
    }
}

impl ConstantValue {
    /// How many levels the value nests, a leaf counting one -- what the cache reader bounds.
    fn depth(&self) -> u8 {
        let below = match self {
            Self::Ty(_) | Self::Constant(_) | Self::ClassConstant { .. } => 0,
            Self::Arithmetic(_, operands) | Self::Bitwise(operands) => {
                operands[0].depth().max(operands[1].depth())
            }
            Self::Table(entries) => entries
                .iter()
                .map(|(_, value)| value.depth())
                .max()
                .unwrap_or(0),
        };
        below.saturating_add(1)
    }

    fn of(parts: &ConstantValueData, scope: &FileScope, lower: &mut TypeLowerer<'_>) -> Self {
        match parts {
            ConstantValueData::Settled(written) => Self::Ty(lower.lower(*written)),
            // Against the namespace and imports where the name is written, which for a `define()`
            // inside a namespace is not the namespace the constant it declares lives in.
            ConstantValueData::Constant { path, anchor, at } => Self::Constant(
                scope
                    .scope_at(*at)
                    .resolve(path.as_str(), *anchor, ImportKind::Constant)
                    .candidates()
                    .map(|candidate| lower.interner.name(candidate.fqn()))
                    .collect(),
            ),
            ConstantValueData::Arithmetic { operator, operands } => {
                let [left, right] = operands.as_ref();
                Self::Arithmetic(
                    *operator,
                    Box::new([Self::of(left, scope, lower), Self::of(right, scope, lower)]),
                )
            }
            ConstantValueData::Bitwise(operands) => {
                let [left, right] = operands.as_ref();
                Self::Bitwise(Box::new([
                    Self::of(left, scope, lower),
                    Self::of(right, scope, lower),
                ]))
            }
            ConstantValueData::ClassConstant { class, name } => Self::ClassConstant {
                class: lower.lower(*class),
                name: lower.interner.name(name.as_str()),
            },
            ConstantValueData::Table(entries) => Self::Table(
                entries
                    .iter()
                    .map(|(key, part)| {
                        (
                            lower.interner.name(key.as_str()),
                            Self::of(part, scope, lower),
                        )
                    })
                    .collect(),
            ),
        }
    }
}

impl lspkit_memsize::MemSize for ConstantRow {
    fn heap_size(&self) -> usize {
        self.value.heap_size()
    }
}

impl lspkit_memsize::MemSize for ConstantValue {
    /// The names a part may reach are interned and counted with the interner, so a part owns only
    /// the slices and boxes that hold it.
    fn heap_size(&self) -> usize {
        match self {
            Self::Ty(_) | Self::ClassConstant { .. } => 0,
            Self::Table(entries) => {
                std::mem::size_of_val(&**entries)
                    + entries
                        .iter()
                        .map(|(_, value)| value.heap_size())
                        .sum::<usize>()
            }
            Self::Constant(names) => std::mem::size_of_val(&**names),
            Self::Arithmetic(_, operands) | Self::Bitwise(operands) => {
                std::mem::size_of_val(&**operands)
                    + operands.iter().map(Self::heap_size).sum::<usize>()
            }
        }
    }
}
