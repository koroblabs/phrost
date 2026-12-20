//! Evaluating what a call wrote as a literal: the string a parameter receives, a constant's text or
//! number, a flags expression, and whether a literal satisfies a string, kind or class test.

use super::*;

/// How many constants deep a value naming constants is followed. PHP refuses a cycle, and a set of
/// flags built from flags built from flags is as deep as anybody writes.
const CONSTANT_DEPTH: u8 = 3;

impl IndexView<'_> {
    /// The string the call passes at `position`, or the parameter's default when it passes nothing
    /// there -- a quoted literal either way, or a constant whose declaration holds one.
    ///
    /// `get_post($id)` passes no `$output`, and its default is the constant `OBJECT`, declared by
    /// `define('OBJECT', 'OBJECT')` in a file of its own. `None` for anything else, which is a call
    /// that settles no case and leaves the declaration standing.
    pub(crate) fn string_passed_or_defaulted(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        position: u16,
    ) -> Option<String> {
        if let Some(literal) = super::arguments_from(at.literals, params, position).first() {
            return match literal.kind {
                phrost_hir::body::ArgumentLiteral::Constant
                | phrost_hir::body::ArgumentLiteral::ClassConstant => {
                    self.constant_string(at.offset, literal.value.as_str())
                }
                _ if literal.wrote_its_value() => Some(literal.value.as_str().to_owned()),
                _ => None,
            };
        }
        // Written but not a literal: a variable says nothing this can compare.
        if at.arity()? > position {
            return None;
        }
        let default = params
            .get(usize::from(position))?
            .default
            .as_deref()?
            .trim();
        match unquoted(default) {
            Some(text) => Some(text.to_owned()),
            None => self.constant_string(at.offset, default),
        }
    }

    /// The branch of a function's string-test chain that a call written as *text* picks -- the
    /// completion chain's reader, which has the arguments as characters and no call node.
    ///
    /// The same three sources as [`Self::string_passed_or_defaulted`]: a quoted literal, a constant,
    /// or the parameter's default when the call wrote nothing there. Only a branch that is a written
    /// type, since the others need the call.
    pub(crate) fn literal_case_for_text(
        &self,
        offset: phrost_model::TextSize,
        fqn: &str,
        arguments: &[Box<str>],
    ) -> Option<Held> {
        let phrost_sema::Contract::LiteralCases {
            argument,
            cases,
            otherwise,
        } = self.function_contract(fqn)?
        else {
            return None;
        };
        let params = self.function_params(fqn)?;
        let written = match arguments.get(usize::from(*argument)) {
            Some(text) => text.trim().to_owned(),
            None => params
                .get(usize::from(*argument))?
                .default
                .as_deref()?
                .trim()
                .to_owned(),
        };
        let value = match unquoted(&written) {
            Some(text) => text.to_owned(),
            None => self.constant_string(offset, &written)?,
        };
        let branch = cases
            .iter()
            .find(|(literal, _)| literal.as_str() == value)
            .map_or(otherwise.clone(), |(_, branch)| branch.clone());
        match branch {
            phrost_sema::ReturnBranch::Ty(ty) => Some(Held::Stored { ty, scope: None }),
            _ => None,
        }
    }

    /// The string a global constant holds, from either way of declaring one: `const X = 'v';` or
    /// `define('X', 'v');`.
    fn constant_string(&self, offset: phrost_model::TextSize, name: &str) -> Option<String> {
        let (text, ..) = self.constant_declared_after_name(offset, name)?;
        let text = text.trim_start();
        // After the name: `= 'v';` for `const`, and `', 'v' )` for `define` -- whose name is the
        // quoted first argument, so what follows it is its closing quote and a comma.
        let value = match text.strip_prefix('=') {
            Some(rest) => rest.trim().trim_end_matches(';').trim(),
            None => text
                .trim_start_matches(['\'', '"'])
                .trim_start()
                .strip_prefix(',')?
                .trim()
                .trim_end_matches(';')
                .trim_end()
                .trim_end_matches(')')
                .trim(),
        };
        unquoted(value).map(str::to_owned)
    }

    /// The number a global constant holds, read off its own declaration.
    ///
    /// Not stored anywhere: a constant's value is text in whichever file declares it, and the index
    /// keeps a range rather than a value -- the same bargain hover already makes to show `case
    /// SHIPPED = 'shipped'`. Read once, for the one call whose conditional return type turns on a
    /// number, which is `pathinfo` and its handful of neighbours.
    ///
    /// A number, or a `|` of numbers and constants -- `private const MODE = \\FilesystemIterator::SKIP_DOTS
    /// | self::FOLLOW;`, which is how a class keeps the flags it hands one call after another. Any
    /// other expression -- `PATHINFO_ALL & ~PATHINFO_DIRNAME` -- is arithmetic nothing here evaluates,
    /// and answering `None` for it leaves the declaration's own union standing.
    fn constant_number(&self, offset: phrost_model::TextSize, name: &str) -> Option<i64> {
        self.constant_number_within(offset, name, CONSTANT_DEPTH)
    }

    fn constant_number_within(
        &self,
        offset: phrost_model::TextSize,
        name: &str,
        depth: u8,
    ) -> Option<i64> {
        let (text, declared, class) = self.constant_declared_after_name(offset, name)?;
        let value = text
            .trim_start()
            .strip_prefix('=')?
            .trim()
            .trim_end_matches(';')
            .trim();
        if let Ok(number) = value.parse() {
            return Some(number);
        }
        let depth = depth.checked_sub(1)?;
        let mut combined = 0_i64;
        for operand in value
            .split('|')
            .map(|operand| operand.trim().trim_matches(['(', ')']).trim())
        {
            combined |= match operand.parse::<i64>() {
                Ok(number) => number,
                // The class the value is written in, whatever class the call reached it through.
                Err(_)
                    if let Some((written, constant)) = operand.split_once("::")
                        && (written.eq_ignore_ascii_case("self")
                            || written.eq_ignore_ascii_case("static")) =>
                {
                    let class = class.as_deref()?;
                    self.constant_number_within(offset, &format!("\\{class}::{constant}"), depth)?
                }
                // A name is relative to the file the value is written in, which the scope at the
                // declaration answers when that file is the one open -- and otherwise only a name
                // written whole means the same thing at the call.
                Err(_) if self.current_file_id() == Some(declared.file) => {
                    self.constant_number_within(declared.name_range.start(), operand, depth)?
                }
                Err(_) if operand.starts_with('\\') => {
                    self.constant_number_within(offset, operand, depth)?
                }
                Err(_) => return None,
            };
        }
        Some(combined)
    }

    /// What a constant's declaration writes after its name -- `= 4096;` -- for a global constant and
    /// for one of a class, which is `Foo::NAME`, `\\Foo::NAME` or `self::NAME` as the call wrote it.
    ///
    /// The anchor from the name rather than assumed relative, which is the pair `NameAnchor::of`
    /// hands back: a call writes `\\JSON_THROW_ON_ERROR` as often as `JSON_THROW_ON_ERROR`, and
    /// reading the first as a relative name with a separator still on it resolves nothing. The
    /// class half is looked up the same way, as a class, and `self` and `static` are the class the
    /// call is written in -- which for a constant is the same answer, since a constant `static::`
    /// reaches through a subclass is one the subclass may redeclare, and then the declaration this
    /// finds is the parent's and the value may not be.
    ///
    /// With where the declaration is, and the class it is a constant of, for a value that names more
    /// constants.
    fn constant_declared_after_name(
        &self,
        offset: phrost_model::TextSize,
        name: &str,
    ) -> Option<(String, crate::SymbolLocation, Option<String>)> {
        let mut owner = None;
        let declared = match name.rsplit_once("::") {
            Some((class, constant)) => {
                let class = match class {
                    _ if class.eq_ignore_ascii_case("self")
                        || class.eq_ignore_ascii_case("static") =>
                    {
                        self.enclosing_class(offset)?
                    }
                    _ => {
                        let (anchor, path) = phrost_hir::NameAnchor::of(class);
                        self.resolve_name(offset, path, anchor, phrost_hir::ImportKind::ClassLike)?
                            .fqn
                    }
                };
                // A constant and not an enum's case, which the same lookup finds and which is an
                // object whatever its backing value is.
                let table = self.members(class.as_str());
                if table
                    .find(phrost_sema::MemberKind::ClassConstant, constant)?
                    .row
                    .kind
                    != phrost_sema::MemberKind::ClassConstant
                {
                    return None;
                }
                owner = Some(class.as_str().to_owned());
                self.member_location(
                    class.as_str(),
                    phrost_sema::MemberKind::ClassConstant,
                    constant,
                )?
            }
            None => {
                let (anchor, path) = phrost_hir::NameAnchor::of(name);
                self.resolve_name(offset, path, anchor, phrost_hir::ImportKind::Constant)?
            }
        };
        let text = self.source_between(
            declared.file,
            phrost_model::TextRange::new(declared.name_range.end(), declared.full_range.end()),
        )?;
        Some((text, declared, owner))
    }

    /// The number a `|` of operands stands for: digits as written, and each constant looked up where
    /// it is declared. A set of flags a call writes and the mask a docblock tests it against are
    /// both spelled this way. `None` when any operand reads as nothing, because the bit it stands
    /// for may be the one that matters.
    fn flags_value(&self, offset: phrost_model::TextSize, operands: &str) -> Option<i64> {
        let mut combined = 0_i64;
        for operand in operands.split('|') {
            combined |= match operand.parse::<i64>() {
                Ok(number) => number,
                Err(_) => self.constant_number(offset, operand)?,
            };
        }
        Some(combined)
    }

    /// Whether a default written as a constant, or as flags of them, satisfies a number test.
    ///
    /// `pathinfo(string $path, int $flags = PATHINFO_ALL)` with `($flags is 15 ? array : string)`:
    /// lowering reads a default written in digits and cannot read one that names a constant, whose
    /// value is declared elsewhere -- so every `pathinfo($path)`, which is nearly every call, settled
    /// nothing and read as the union of both branches. Looked up the way a constant the call wrote
    /// is, and only as a global name: a default is written where the function is declared, and a
    /// name relative to *that* namespace means nothing at the call.
    pub(crate) fn named_default_satisfies(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        argument: u16,
        test: &phrost_sema::ConditionTest,
    ) -> Option<bool> {
        let default = params.get(usize::from(argument))?.default.as_deref()?;
        let identifier = |text: &str| {
            text.bytes()
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
                && text
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        };
        let mut operands = String::new();
        for operand in default.split('|').map(str::trim) {
            if !operands.is_empty() {
                operands.push('|');
            }
            if identifier(operand) {
                operands.push('\\');
                operands.push_str(operand);
                continue;
            }
            // `self::CURRENT_AS_FILEINFO` -- how a class writes a flag of its own as a default. The
            // class is the one the call is made on, whose constant it is or inherits; any other
            // class is read as a global name, for the reason above.
            if let Some((class, constant)) = operand.split_once("::")
                && identifier(constant)
            {
                let class = match class {
                    _ if class.eq_ignore_ascii_case("self")
                        || class.eq_ignore_ascii_case("static") =>
                    {
                        at.receiver.iter().find_map(|held| match held {
                            Held::Class(class) | Held::Applied { class, .. } => {
                                Some(class.as_str().to_owned())
                            }
                            _ => None,
                        })?
                    }
                    _ if class.trim_start_matches('\\').split('\\').all(identifier) => {
                        class.trim_start_matches('\\').to_owned()
                    }
                    _ => return None,
                };
                operands.push('\\');
                operands.push_str(&class);
                operands.push_str("::");
                operands.push_str(constant);
                continue;
            }
            if operand.parse::<i64>().is_err() {
                return None;
            }
            operands.push_str(operand);
        }
        let value = self.flags_value(at.offset, &operands)?;
        match test {
            phrost_sema::ConditionTest::Number(wanted) => Some(value == *wanted),
            phrost_sema::ConditionTest::Mask(mask) => {
                Some(value & !self.flags_value(at.offset, mask.as_str())? == 0)
            }
            _ => None,
        }
    }

    /// Whether the literal a call wrote satisfies a test.
    pub(crate) fn literal_satisfies(
        &self,
        offset: phrost_model::TextSize,
        literal: &phrost_hir::body::LiteralArgument,
        test: &phrost_sema::ConditionTest,
    ) -> Option<bool> {
        let keyword = literal.kind == phrost_hir::body::ArgumentLiteral::Keyword;
        // A constant of a class answers only what its number settles. It may be an enum's case, a
        // class-string or `null`, and what it is is in a declaration this does not read for those.
        if literal.kind == phrost_hir::body::ArgumentLiteral::ClassConstant
            && !matches!(
                test,
                phrost_sema::ConditionTest::Number(_) | phrost_sema::ConditionTest::Mask(_)
            )
        {
            return None;
        }
        Some(match test {
            phrost_sema::ConditionTest::Null => keyword && literal.value.as_str() == "null",
            phrost_sema::ConditionTest::True => keyword && literal.value.as_str() == "true",
            phrost_sema::ConditionTest::False => keyword && literal.value.as_str() == "false",
            phrost_sema::ConditionTest::Literal(wanted) => {
                literal.wrote_its_value() && literal.value == *wanted
            }
            // The number a flag stands for, which the call writes as the constant that names it --
            // `pathinfo($path, PATHINFO_EXTENSION)`, never `pathinfo($path, 4)`. So the digits are
            // compared where they were written and the constant is looked up where it is declared.
            phrost_sema::ConditionTest::Number(wanted) => match literal.kind {
                phrost_hir::body::ArgumentLiteral::Number => {
                    literal.value.as_str().parse::<i64>().ok() == Some(*wanted)
                }
                phrost_hir::body::ArgumentLiteral::Constant => {
                    self.constant_number(offset, literal.value.as_str()) == Some(*wanted)
                }
                // Unread is unknown rather than a miss: the declaration may be `self::A | self::B`.
                phrost_hir::body::ArgumentLiteral::ClassConstant => {
                    self.constant_number(offset, literal.value.as_str())? == *wanted
                }
                // `A | B`, each operand read as one of the two above. One that reads as nothing
                // leaves the whole unknown rather than false: the flag may be set in it.
                phrost_hir::body::ArgumentLiteral::Flags => {
                    self.flags_value(offset, literal.value.as_str())? == *wanted
                }
                _ => false,
            },
            // Every bit the call set is one the mask names. A number, a constant or a set of flags
            // the call wrote; anything else is no int, and so in no mask.
            phrost_sema::ConditionTest::Mask(operands) => {
                let written = match literal.kind {
                    phrost_hir::body::ArgumentLiteral::Number
                    | phrost_hir::body::ArgumentLiteral::Flags => {
                        self.flags_value(offset, literal.value.as_str())?
                    }
                    phrost_hir::body::ArgumentLiteral::Constant
                    | phrost_hir::body::ArgumentLiteral::ClassConstant => {
                        self.constant_number(offset, literal.value.as_str())?
                    }
                    _ => return Some(false),
                };
                written & !self.flags_value(offset, operands.as_str())? == 0
            }
            // A string and `Foo::class` share one slot, because both are strings at runtime -- so
            // the only thing that tells them apart is whether the project declares a class by that
            // name.
            phrost_sema::ConditionTest::ClassString(bound) => {
                if !literal.wrote_its_value() {
                    return Some(false);
                }
                return self.names_a_class_of(offset, literal.value.as_str(), *bound);
            }
            // What a string holds, read off the text the call wrote. An interpolated string is a
            // skeleton with a hole where each expression was, and whatever fills a hole, the text
            // around it is still there: `"SELECT * FROM {$table}"` is not falsy whatever `$table`
            // holds. A keyword or a number is no string at all, and a constant is whatever its
            // declaration says, which is not read here.
            phrost_sema::ConditionTest::NonEmptyString
            | phrost_sema::ConditionTest::NonFalsyString => {
                let falsy_too = matches!(test, phrost_sema::ConditionTest::NonFalsyString);
                match literal.kind {
                    phrost_hir::body::ArgumentLiteral::Text => {
                        string_holds(literal.value.as_str(), falsy_too)
                    }
                    phrost_hir::body::ArgumentLiteral::Interpolated => {
                        let written = literal
                            .value
                            .as_str()
                            .chars()
                            .filter(|&found| found != phrost_hir::body::INTERPOLATION_HOLE)
                            .collect::<String>();
                        // Text around a hole proves the string holds something; it proves the string
                        // is not `'0'` only where it could not be that one character by itself.
                        match string_holds(&written, falsy_too) {
                            true => true,
                            false => return None,
                        }
                    }
                    phrost_hir::body::ArgumentLiteral::Keyword
                    | phrost_hir::body::ArgumentLiteral::Number
                    | phrost_hir::body::ArgumentLiteral::Flags => false,
                    phrost_hir::body::ArgumentLiteral::Constant
                    | phrost_hir::body::ArgumentLiteral::ClassConstant => return None,
                }
            }
            // A literal is a string, a number or a keyword, and none of them is an object.
            phrost_sema::ConditionTest::Instance(_) => false,
            // And every one of them is a scalar but `null`; a constant is whatever it was declared.
            phrost_sema::ConditionTest::Scalar => match literal.kind {
                phrost_hir::body::ArgumentLiteral::Keyword => literal.value.as_str() != "null",
                phrost_hir::body::ArgumentLiteral::Constant => return None,
                _ => true,
            },
            // Settled from the argument's type or from a guard above the call, not from what was
            // written -- see `settled_branch`.
            phrost_sema::ConditionTest::OfKind(_)
            | phrost_sema::ConditionTest::OfKindOrInstance { .. }
            | phrost_sema::ConditionTest::NonEmpty
            | phrost_sema::ConditionTest::Empty
            | phrost_sema::ConditionTest::Shape { .. } => {
                return None;
            }
        })
    }

    /// Whether a value is of `kind` or an instance of `class`, when that can be told.
    ///
    /// `None` for anything the value's type does not settle: `mixed`, a union, and an object whose
    /// class is not known -- each could be either.
    pub(crate) fn is_kind_or_instance(
        &self,
        at: &CallFacts<'_>,
        held: &Held,
        kind: phrost_model::BuiltinTy,
        class: phrost_ty::TypeId,
    ) -> Option<bool> {
        let found = self.kind_of_held(at.hir, held)?;
        if found == kind {
            return Some(true);
        }
        match found {
            phrost_model::BuiltinTy::Mixed => None,
            phrost_model::BuiltinTy::Object => {
                let types = self.skeleton.types();
                let named = match types.get(class) {
                    phrost_ty::TypeRef::Generic { base, .. } => types.get(*base),
                    other => other,
                };
                let phrost_ty::TypeRef::Named(wanted) = named else {
                    return None;
                };
                let held_class = self.class_of_held(at.offset, at.hir, held)?;
                Some(
                    held_class.as_str().eq_ignore_ascii_case(wanted.as_str())
                        || self.descends_from(held_class.as_str(), wanted.as_str(), INHERIT_DEPTH),
                )
            }
            // Every other kind is a scalar, which is neither.
            _ => Some(false),
        }
    }

    /// Whether a value is an instance of `class`, when that can be told.
    ///
    /// Asked of every operand of a union, with the null asked apart: `?\Closure` given a closure or
    /// nothing is either, and only an answer every operand agrees on settles the test. An operand
    /// is judged the way a declaration is -- the same class or one below it is an instance, an
    /// unrelated class with nothing below it to bridge them is not, and a parent or an interface
    /// may be either, so it says nothing.
    pub(crate) fn is_instance(
        &self,
        at: &CallFacts<'_>,
        held: &Held,
        class: phrost_ty::TypeId,
    ) -> Option<bool> {
        let types = self.skeleton.types();
        let named = match types.get(class) {
            phrost_ty::TypeRef::Generic { base, .. } => types.get(*base),
            other => other,
        };
        let phrost_ty::TypeRef::Named(wanted) = named else {
            return None;
        };
        let operand = |kind: Option<phrost_model::BuiltinTy>, named: Option<Name>| match kind? {
            phrost_model::BuiltinTy::Mixed => None,
            phrost_model::BuiltinTy::Object => match self.relate_classes(&named?, wanted) {
                phrost_ty::compat::Fit::Accepted => Some(true),
                phrost_ty::compat::Fit::Rejected => Some(false),
                _ => None,
            },
            // A closure is held as what invoking it gives back, with `Closure` for its class -- and
            // a `callable` that is not one may still be a string or an array, so only a yes counts.
            phrost_model::BuiltinTy::Callable => (self.relate_classes(&named?, wanted)
                == phrost_ty::compat::Fit::Accepted)
                .then_some(true),
            // Every other kind is a scalar, an array or a null, which is no instance of anything.
            _ => Some(false),
        };
        let mut answers = match self.union_operands(at.offset, at.hir, held) {
            Some(operands) => operands
                .into_iter()
                .map(|one| operand(one.kind, one.class))
                .collect::<Vec<_>>(),
            None => vec![operand(
                self.kind_of_held(at.hir, held),
                self.class_of_held(at.offset, at.hir, held),
            )],
        };
        if self.null_reach_of(at.hir, held) != crate::SentinelReach::Impossible {
            answers.push(Some(false));
        }
        let first = answers.first().copied().flatten()?;
        answers
            .iter()
            .all(|answer| *answer == Some(first))
            .then_some(first)
    }

    /// Whether a string names a class, and one of `bound` or below it where the test was written
    /// over one.
    ///
    /// The class itself and not an instance of it, so there is no subclass to leave room for: a
    /// named class either descends from the bound or does not. A bound the project does not declare
    /// is no bound -- it is a template, or a class nothing here can see, and either way the test is
    /// what it was before it carried one.
    pub(crate) fn names_a_class_of(
        &self,
        offset: phrost_model::TextSize,
        written: &str,
        bound: Option<phrost_ty::TypeId>,
    ) -> Option<bool> {
        let Some(class) = self.written_class(offset, written) else {
            return Some(false);
        };
        let types = self.skeleton.types();
        let bound = bound.and_then(|bound| match types.get(bound) {
            phrost_ty::TypeRef::Named(name) if self.class_header(name.as_str()).is_some() => {
                Some(name.clone())
            }
            _ => None,
        });
        let Some(bound) = bound else {
            return Some(true);
        };
        Some(
            class.as_str().eq_ignore_ascii_case(bound.as_str())
                || self.descends_from(class.as_str(), bound.as_str(), INHERIT_DEPTH),
        )
    }

    /// Whether a value is a scalar, when that can be told: every operand of a union asked, the null
    /// apart, and only an answer they all agree on settles it. A `callable` may be a string or an
    /// object, so it says nothing.
    pub(crate) fn is_scalar(&self, at: &CallFacts<'_>, held: &Held) -> Option<bool> {
        use phrost_model::BuiltinTy as Kind;
        let operand = |kind: Option<Kind>| match kind? {
            Kind::Int | Kind::Float | Kind::String | Kind::Bool | Kind::True | Kind::False => {
                Some(true)
            }
            Kind::Mixed | Kind::Callable | Kind::Iterable => None,
            _ => Some(false),
        };
        let mut answers = match self.union_operands(at.offset, at.hir, held) {
            Some(operands) => operands
                .into_iter()
                .map(|one| operand(one.kind))
                .collect::<Vec<_>>(),
            None => vec![operand(self.kind_of_held(at.hir, held))],
        };
        if self.null_reach_of(at.hir, held) != crate::SentinelReach::Impossible {
            answers.push(Some(false));
        }
        let first = answers.first().copied().flatten()?;
        answers
            .iter()
            .all(|answer| *answer == Some(first))
            .then_some(first)
    }
}
