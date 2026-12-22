//! Reading a declaration as code to put somewhere else.

use phrost_body::{InlinedReturns, ParameterUse};
use phrost_hir::{
    BodyId, ExprId, FileHir, ImportKind, NameAnchor,
    body::{ExprData, LiteralKind, StmtData},
};
use phrost_model::{BuiltinTy, Name, RelativeTy, TextRange};

use super::{
    Fragment, HandsBack, Hole, HoleOf, InlinableMethod, InlinedParameter, NotInlinable, Reached,
    ReturnedValue, Slot, UsedAt,
};
use crate::{detached_code::Code, missing_method::ValueHint, view::IndexView};

struct Declared {
    /// The class, for a method.
    container: Option<Name>,
    name_range: TextRange,
    full_range: TextRange,
    params: Vec<phrost_hir::ParamId>,
    body: BodyId,
    docblock: Option<TextRange>,
    by_reference: bool,
    converts_to: Option<&'static str>,
}

impl IndexView<'_> {
    /// Whether `at` is on the name of a declaration with a body, which is the whole of what a menu
    /// can afford to ask: the method's name and its class, `None` for a function.
    pub fn inlinable_name_at(&self, at: TextRange) -> Option<(Option<Name>, Name)> {
        if self.is_template() {
            return None;
        }
        let hir = self.current()?.hir();
        let declared =
            Self::declaration_with_body(hir, |name_range| name_range.contains_range(at))?;
        let location = self.enclosing_declaration(declared.name_range.start())?;
        (location.name_range == declared.name_range).then_some((location.container, location.fqn))
    }

    /// The declaration named at `name_range`, as code to put somewhere else.
    pub fn inlinable_method(
        &self,
        name_range: TextRange,
    ) -> Option<Result<InlinableMethod, NotInlinable>> {
        let open = self.current()?;
        let (hir, text) = (open.hir(), open.text());
        let mut declared = Self::declaration_with_body(hir, |range| range == name_range)?;
        declared.container = self.enclosing_class(name_range.start());
        Some(self.as_inlinable(&Code { hir, text }, &declared))
    }

    fn declaration_with_body(
        hir: &FileHir,
        wanted: impl Fn(TextRange) -> bool,
    ) -> Option<Declared> {
        let converted = |ty: Option<phrost_hir::TypeRefId>| {
            let written = phrost_hir::render::render_type_ref(hir, ty?);
            ["int", "float", "string", "bool"]
                .into_iter()
                .find(|scalar| written.trim_start_matches('?').eq_ignore_ascii_case(scalar))
        };
        for (_, class) in hir.classes() {
            for &id in hir.member_list(class.members) {
                let member = hir.member(id);
                if member.kind == phrost_hir::MemberKind::Method
                    && !member.from_docblock
                    && wanted(member.name_range)
                {
                    return Some(Declared {
                        container: None,
                        name_range: member.name_range,
                        full_range: member.full_range,
                        params: hir.param_list(member.params).to_vec(),
                        body: member.body?,
                        docblock: member.docblock.map(|id| hir.docblock(id).range),
                        by_reference: false,
                        converts_to: converted(member.type_ref),
                    });
                }
            }
        }
        let (_, function) = hir
            .functions()
            .find(|(_, function)| wanted(function.name_range))?;
        Some(Declared {
            container: None,
            name_range: function.name_range,
            full_range: function.full_range,
            params: hir.param_list(function.params).to_vec(),
            body: function.body?,
            docblock: function.docblock.map(|id| hir.docblock(id).range),
            by_reference: function.returns_by_reference,
            converts_to: converted(function.return_type),
        })
    }

    fn as_inlinable(
        &self,
        code: &Code<'_>,
        declared: &Declared,
    ) -> Result<InlinableMethod, NotInlinable> {
        let hir = code.hir;
        let refuse = |at: TextRange, why: &'static str| Err(NotInlinable { why, at });
        let name = declared.name_range;
        if declared.by_reference
            || code.text[..usize::from(name.start())]
                .trim_end()
                .ends_with('&')
        {
            return refuse(name, "It returns a reference.");
        }
        for &id in &declared.params {
            let param = hir.param(id);
            if param.by_reference || param.is_variadic || param.promotion.is_some() {
                return refuse(
                    param.full_range,
                    "A parameter taken by reference or as a list has no one value to put in its \
                     place.",
                );
            }
        }
        let statements = hir.stmt_list(hir.body(declared.body).statements);
        let (Some(&first), Some(body)) = (statements.first(), code.between_braces(declared)) else {
            return refuse(name, "Its body does nothing.");
        };
        if code.means_something_else_elsewhere(body) || code.holds_word(body, "compact") {
            return refuse(
                name,
                "Its body asks about the function it is in, or collects variables by name.",
            );
        }
        let calls = self.file_calls();
        let by_reference: Vec<TextRange> = calls
            .iter()
            .filter(|call| body.contains_range(call.range))
            .flat_map(|call| call.arguments.iter().map(move |argument| (call, argument)))
            .filter(|(call, argument)| {
                self.passed_by_reference(hir, call, argument.value) == Some(true)
            })
            .map(|(_, argument)| hir.expr(argument.value).range())
            .collect();
        let Some(found) = phrost_body::inlinable_body(hir, declared.body, &by_reference) else {
            return refuse(
                name,
                "Its body keeps something of its own: a `static` or a `global`, a variable that \
                 may not be set, a path that returns nothing.",
            );
        };

        // Only what runs in the first statement is known to run before the rest of the body.
        let leading = match hir.stmt(first) {
            StmtData::Expr { expr, .. } => Some(*expr),
            StmtData::Return { value, .. } => *value,
            _ => None,
        };
        let harmless = |call: ExprId| self.only_computes(hir, call);
        let used_at = |at: TextRange| UsedAt {
            at: at.start(),
            reached: leading
                .filter(|&expr| hir.expr(expr).range().contains_range(at))
                .map_or(Reached::Late, |expr| {
                    phrost_body::reached(hir, expr, at, &harmless)
                }),
        };

        let mut holes: Vec<Hole> = Vec::new();
        let mut parameters = Vec::new();
        for (index, (&id, ParameterUse { uses, is_changed })) in
            declared.params.iter().zip(&found.parameters).enumerate()
        {
            let param = hir.param(id);
            for one in uses {
                holes.push(code.variable_hole(one.range, HoleOf::Parameter(index)));
            }
            holes.extend(code.named_in_docblocks(body, &param.name, HoleOf::Parameter(index)));
            parameters.push(InlinedParameter {
                name: param.name.clone(),
                uses: uses.iter().map(|one| used_at(one.range)).collect(),
                is_changed: *is_changed,
                default: param
                    .default
                    .as_ref()
                    .map(|written| (written.clone(), says_the_same_anywhere(written))),
            });
        }
        let mut locals = Vec::new();
        for (name, uses) in &found.locals {
            for one in uses {
                holes.push(code.variable_hole(one.range, HoleOf::Local(name.clone())));
            }
            holes.extend(code.named_in_docblocks(body, name, HoleOf::Local(name.clone())));
            locals.push(name.clone());
        }
        // A string PHP reads as a variable's name, whose place no other spelling can take.
        if holes
            .iter()
            .any(|hole| !code.slice(hole.range).starts_with('$'))
        {
            return refuse(name, "Its body names one of its variables in a string.");
        }

        let mut this = Vec::new();
        let mut names_inside = Vec::new();
        for (variable, at) in phrost_body::variables_written_in(hir, body) {
            if variable.as_str() == "this" {
                let in_a_closure = hir
                    .closures_around(at.start())
                    .any(|(kind, range)| body.contains_range(range) && !kind.is_arrow());
                holes.push(Hole {
                    range: at,
                    slot: match in_a_closure {
                        true => Slot::OutOfReach,
                        false => code.slot_around(at),
                    },
                    of: HoleOf::This,
                });
                this.push(used_at(at));
            } else if !holes.iter().any(|hole| hole.range == at) {
                names_inside.push(variable);
            }
        }
        let mut of_its_class = None;
        let mut of_its_file = None;
        for (at, word) in code.words(body) {
            let after_a_name = code.text[..at].ends_with(['$', '>', ':']);
            let range = code
                .text_range(at, at + word.len())
                .filter(|_| !after_a_name);
            let relative = match word.to_ascii_lowercase().as_str() {
                "self" => RelativeTy::SelfTy,
                "parent" => RelativeTy::Parent,
                "static" if !code.opens_a_static_closure(at + word.len()) => RelativeTy::Static,
                "__class__" | "__trait__" | "__property__" => {
                    of_its_class = Some(word.into());
                    continue;
                }
                "__file__" | "__dir__" | "__line__" | "__namespace__" => {
                    of_its_file = Some(word.into());
                    continue;
                }
                _ => continue,
            };
            holes.extend(range.map(|range| Hole {
                range,
                slot: Slot::Open,
                of: HoleOf::Relative(relative),
            }));
        }
        for (_, reference) in hir.name_refs() {
            if !body.contains_range(reference.range)
                || holes.iter().any(|hole| hole.range == reference.range)
            {
                continue;
            }
            let (path, anchor) = (&reference.path, reference.anchor);
            match anchor {
                NameAnchor::FullyQualified => continue,
                NameAnchor::CurrentNamespace => of_its_file = Some("namespace".into()),
                _ => {}
            }
            let at = reference.range.start();
            let found = match reference.kind {
                ImportKind::ClassLike => self.resolve_written_name(at, path.as_str(), anchor),
                kind => self.resolve_name(at, path.as_str(), anchor, kind),
            };
            holes.push(Hole {
                range: reference.range,
                slot: Slot::Open,
                of: HoleOf::Named {
                    path: path.clone(),
                    anchor,
                    kind: reference.kind,
                    fqn: found.map(|location| location.fqn),
                },
            });
        }
        holes.sort_by_key(|hole| hole.range.start());
        holes.dedup_by_key(|hole| hole.range.start());

        let returned = |value: ExprId| ReturnedValue {
            range: hir.expr(value).range(),
            shape: code.shape_of(value),
            effect: phrost_body::argument_effect(hir, value),
            is_a_place: matches!(
                hir.expr(value),
                ExprData::Variable { .. }
                    | ExprData::Index { .. }
                    | ExprData::PropertyAccess { .. }
                    | ExprData::StaticPropertyAccess { .. }
            ),
        };
        let (value, hands_back, converts_to) = match found.returns {
            InlinedReturns::Never => (None, HandsBack::Nothing, None),
            InlinedReturns::Anywhere(values) => (
                None,
                HandsBack::Anywhere,
                declared.converts_to.filter(|scalar| {
                    !values
                        .iter()
                        .all(|&value| self.is_already(hir, value, scalar))
                }),
            ),
            InlinedReturns::Last {
                statement,
                value,
                alone,
            } => {
                let as_value = returned(value);
                let hands_back = HandsBack::AtTheEnd {
                    statement,
                    value: as_value.range,
                    effect: as_value.effect,
                    variable: match hir.expr(value) {
                        ExprData::Variable { name, .. } => Some(name.clone()),
                        _ => None,
                    },
                };
                let converts = declared
                    .converts_to
                    .filter(|scalar| !self.is_already(hir, value, scalar));
                // A variable of its own has to be written before the value is.
                let alone = alone && found.locals.is_empty();
                (alone.then_some(as_value), hands_back, converts)
            }
        };

        Ok(InlinableMethod {
            code: code.fragment(body, holes),
            value,
            hands_back,
            parameters,
            locals,
            names_inside,
            statements: statements.len(),
            this,
            hidden: self.first_hidden(hir, body, declared.container.as_ref(), &by_reference),
            of_its_class,
            of_its_file,
            converts_to,
            declaration: code.whole_declaration(declared),
        })
    }

    /// Whether the call is to one of PHP's own functions and hands it nothing it could change or
    /// call back.
    fn only_computes(&self, hir: &FileHir, call: ExprId) -> bool {
        let ExprData::FunctionCall { name, args, .. } = hir.expr(call) else {
            return false;
        };
        let name = hir.name_ref(*name);
        let at = hir.expr(call).range();
        self.resolve_name(
            name.range.start(),
            name.path.as_str(),
            name.anchor,
            ImportKind::Function,
        )
        .and_then(|found| self.skeleton.file(found.file))
        .is_some_and(|file| file.origin() == phrost_model::SourceOrigin::Stub)
            && !hir.expr_list(*args).iter().any(|&argument| {
                matches!(
                    hir.expr(argument),
                    ExprData::Closure { .. }
                        | ExprData::CallableFunction { .. }
                        | ExprData::CallableMember { .. }
                )
            })
            && !self
                .file_calls()
                .iter()
                .filter(|site| site.range == at)
                .any(|site| {
                    site.arguments.iter().any(|argument| {
                        self.passed_by_reference(hir, site, argument.value) != Some(false)
                    })
                })
    }

    /// Whether what is returned is the declared scalar before anything converts it.
    fn is_already(&self, hir: &FileHir, value: ExprId, scalar: &str) -> bool {
        let named = |ty: BuiltinTy| match ty {
            BuiltinTy::Int => "int",
            BuiltinTy::Float => "float",
            BuiltinTy::String => "string",
            BuiltinTy::Bool | BuiltinTy::True | BuiltinTy::False => "bool",
            _ => "",
        };
        match hir.expr(value) {
            ExprData::Not { .. }
            | ExprData::NullTest { .. }
            | ExprData::BoolTest { .. }
            | ExprData::Comparison { .. }
            | ExprData::Logical { .. }
            | ExprData::Instanceof { .. } => scalar == "bool",
            ExprData::Operator { produces, .. } => named(*produces) == scalar,
            ExprData::Cast { to, .. } => named(*to) == scalar,
            ExprData::Literal { kind, .. } => match kind {
                LiteralKind::Int => scalar == "int",
                LiteralKind::Float => scalar == "float",
                LiteralKind::String => scalar == "string",
                LiteralKind::True | LiteralKind::False => scalar == "bool",
                // A nullable one takes it as it is, and no other is given it.
                LiteralKind::Null => true,
            },
            ExprData::Conditional {
                then_branch: Some(one),
                else_branch: other,
                ..
            } => self.is_already(hir, *one, scalar) && self.is_already(hir, *other, scalar),
            data => {
                let at = data.range().start();
                phrost_body::value_path_of(hir, value)
                    .and_then(|path| self.hint_held_by(hir, at, &path))
                    .is_some_and(
                        |(hint, _)| matches!(hint, ValueHint::Kind(kind) if kind == scalar),
                    )
            }
        }
    }
}

impl Code<'_> {
    /// The body without its braces and the blank inside them.
    fn between_braces(&self, declared: &Declared) -> Option<TextRange> {
        let first = self
            .hir
            .stmt_list(self.hir.body(declared.body).statements)
            .first()?;
        let mut opens = self.before_blank(usize::from(self.hir.stmt(*first).range().start()));
        // An empty statement is not in the tree.
        while self.text[..opens].ends_with(';') {
            opens = self.before_blank(opens - 1);
        }
        let closes = usize::from(declared.full_range.end()).checked_sub(1)?;
        if !self.text[..opens].ends_with('{') || !self.text[closes..].starts_with('}') {
            return None;
        }
        let inside = &self.text[opens..closes];
        let from = opens + (inside.len() - inside.trim_start().len());
        self.text_range(from, opens + inside.trim_end().len())
    }

    /// The declaration with everything above it that is its own, and one of the blank lines around
    /// it.
    fn whole_declaration(&self, declared: &Declared) -> TextRange {
        let full = declared.full_range;
        let start = declared
            .docblock
            .map_or(full.start(), |above| above.start().min(full.start()));
        let (start, end) = (usize::from(start), usize::from(full.end()));
        let line = self.text[..start].rfind('\n').map_or(0, |at| at + 1);
        let rest = &self.text[end..];
        let ends = rest.find('\n').map_or(self.text.len(), |at| end + at + 1);
        let alone =
            self.text[line..start].trim().is_empty() && self.text[end..ends].trim().is_empty();
        if !alone {
            return TextRange::new(
                declared
                    .docblock
                    .map_or(full.start(), |above| above.start().min(full.start())),
                full.end(),
            );
        }
        let after = &self.text[ends..];
        let next = after.find('\n').map_or(after.len(), |at| at + 1);
        let whole = match after[..next].trim().is_empty() && next > 0 {
            true => (line, ends + next),
            false => {
                let above = self.text[..line]
                    .trim_end_matches([' ', '\t', '\n', '\r'])
                    .len();
                let kept = self.text[above..line]
                    .find('\n')
                    .map_or(line, |at| above + at + 1);
                (kept, ends)
            }
        };
        self.text_range(whole.0, whole.1).unwrap_or(full)
    }

    fn variable_hole(&self, range: TextRange, of: HoleOf) -> Hole {
        let captured = self.hir.expressions().any(|(_, data)| {
            matches!(data, ExprData::Closure { captures, .. }
                if self.hir.expr_list(*captures).iter()
                    .any(|&id| self.hir.expr(id).range() == range))
        });
        let slot = match captured {
            true => Slot::Captured,
            false => self.slot_around(range),
        };
        Hole { range, slot, of }
    }

    /// `$name` as the docblocks inside `body` write it.
    fn named_in_docblocks(&self, body: TextRange, name: &Name, of: HoleOf) -> Vec<Hole> {
        let written = format!("${name}");
        self.hir
            .comment_ranges()
            .iter()
            .filter(|comment| body.contains_range(**comment))
            .filter(|comment| self.slice(**comment).starts_with("/**"))
            .flat_map(|comment| {
                let text = self.slice(*comment);
                let from = usize::from(comment.start());
                text.match_indices(&written)
                    .filter(|(at, _)| {
                        !text[at + written.len()..]
                            .starts_with(|ch: char| ch.is_alphanumeric() || ch == '_')
                    })
                    .filter_map(|(at, _)| self.text_range(from + at, from + at + written.len()))
                    .collect::<Vec<_>>()
            })
            .map(|range| Hole {
                range,
                slot: Slot::Name,
                of: of.clone(),
            })
            .collect()
    }

    /// Whether the `static` ending at `at` is `static fn` or `static function`.
    fn opens_a_static_closure(&self, at: usize) -> bool {
        let after = &self.text[self.past_blank(at)..];
        let word = after
            .split(|ch: char| !ch.is_ascii_alphabetic())
            .next()
            .unwrap_or_default();
        word.eq_ignore_ascii_case("fn") || word.eq_ignore_ascii_case("function")
    }

    fn fragment(&self, range: TextRange, holes: Vec<Hole>) -> Fragment {
        let from = usize::from(range.start());
        let strings: Vec<TextRange> = self.strings_across_lines(range).collect();
        let text = self.slice(range);
        let margins = text
            .match_indices('\n')
            .filter_map(|(at, _)| {
                let line = &text[at + 1..];
                let line = line.split('\n').next().unwrap_or_default();
                let blank = line.len() - line.trim_start_matches([' ', '\t']).len();
                let start = from + at + 1;
                (!line.trim().is_empty())
                    .then(|| self.text_range(start, start + blank))
                    .flatten()
            })
            .filter(|margin| {
                !strings
                    .iter()
                    .any(|string| string.start() < margin.start() && margin.start() < string.end())
            })
            .collect();
        Fragment {
            range,
            text: text.into(),
            holes,
            margins,
        }
    }
}

/// Whether a default means the same in every file: no name in it but the words of the language.
fn says_the_same_anywhere(written: &str) -> bool {
    let mut quotes = written.chars().filter(|ch| matches!(ch, '\'' | '"'));
    let one_string = written.starts_with(['\'', '"'])
        && written.len() > 1
        && quotes.next() == written.chars().next_back()
        && quotes.count() == 1;
    one_string
        || written
            .split(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '_' | '\\')))
            .filter(|word| {
                word.starts_with(|ch: char| ch.is_alphabetic() || matches!(ch, '_' | '\\'))
            })
            .all(|word| {
                ["true", "false", "null", "array"]
                    .iter()
                    .any(|own| word.eq_ignore_ascii_case(own))
            })
}
