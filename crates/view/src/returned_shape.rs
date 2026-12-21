//! The keys an array a body returns actually holds.
//!
//! `public function getStoreSales(): ?array` says the value is an array and nothing about what is
//! in it, and on the reference project **866 of 2 088** declarations returning `array` or `?array`
//! hand back a keyed literal written out three lines below the signature. Everything a reader
//! wants -- which keys exist, what each holds -- is in that literal, and the generated `@return`
//! was throwing all of it away and writing the word the signature already said.
//!
//! # Why it is here and not where the body's return type is read
//!
//! [`phrost_lower`]'s `returned_from_body` answers the same question at ingest, syntactically, for
//! a declaration that names *no* return. It cannot answer this one: `'payment' => $this->pay()`
//! names a type only after resolution, and resolution is a whole index away from lowering. So this
//! is the resolved half, asked at the request rather than stored -- which is also what makes it
//! free. It runs when somebody asks for a docblock on one declaration, so the cost is a handful of
//! path resolutions on a gesture, and nothing is held.
//!
//! # All or nothing
//!
//! The rule `phrost_lower`'s module states, for the same reason: a body whose returns this cannot
//! read settles nothing rather than settling from the ones it can. `return ['a' => 1];` beside
//! `return $this->rows();` is not a shape, and writing the first would state a claim the code does
//! not make. So one unreadable return gives the whole declaration back to what it said before.

use phrost_hir::{
    BodyId, ExprId, FileHir,
    body::{ArrayElementKind, ExprData, LiteralKind},
};

use crate::{resolve::Held, variables::Naming, view::FOLLOW_LIMIT, view::IndexView};

/// How many keys a generated shape may name.
///
/// Past this the tag is no longer something a person reads -- a framework's render array is a
/// literal with dozens of entries, and a `@return` spanning a screen is worse than the word
/// `array`. The declaration keeps what it said rather than being given a shape nobody can scan.
const MOST_KEYS: usize = 24;

/// How long a resolved array type may be before it is no longer worth writing, for the same reason:
/// a list of records nested three deep is a tag nobody reads.
const MOST_CHARACTERS: usize = 240;

/// What one value says about the array it is handed as -- see [`IndexView::array_written_as`].
pub(crate) enum ArrayWritten {
    Null,
    Empty,
    Shape(String),
}

impl IndexView<'_> {
    /// The shape every `return` of `body` agrees on, written as a docblock writes it.
    ///
    /// `None` unless every return hands back either `null` -- which the declaration's own `?`
    /// already carries -- or an array literal keyed entirely by string literals, and every such
    /// literal names the same keys. Two literals that disagree describe two shapes, and a caller
    /// told about one of them would be told something false about the other.
    ///
    /// Class names are qualified: the text is going into a file to be read anywhere, and this
    /// index reads it back.
    pub(crate) fn returned_shape(&self, hir: &FileHir, body: BodyId) -> Option<String> {
        // A `return` inside a generator hands its value to `Generator::getReturn()` rather than to
        // the caller, so it says nothing about what the declaration produces. The same exclusion
        // `incompatible_returns` makes, for the same reason.
        if hir.body(body).is_generator {
            return None;
        }

        let values = phrost_body::returned_values(hir, hir.body(body).statements)
            .into_iter()
            // A bare `return;` hands back no value. PHP refuses one in a function declaring a
            // type, so this is a file that does not run -- and there is nothing to read either way.
            .map(|value| value.and_then(|value| self.array_written_as(hir, value)));
        Self::agreed_shape(values)
    }

    /// What one value handed somewhere an array is declared says about that array: nothing (a
    /// `null`, which the declaration's own `?` carries), the empty array, or a shape.
    ///
    /// `None` when it says none of those -- a value this cannot read, which under the all-or-nothing
    /// rule settles the whole question. One reading for every place a value meets a bare `array`:
    /// what a body returns and what a caller passes are the same question about different values.
    pub(crate) fn array_written_as(&self, hir: &FileHir, value: ExprId) -> Option<ArrayWritten> {
        Some(match hir.expr(value) {
            ExprData::Literal {
                kind: LiteralKind::Null,
                ..
            } => ArrayWritten::Null,
            ExprData::ArrayLiteral { elements, .. } if hir.expr_list(*elements).is_empty() => {
                ArrayWritten::Empty
            }
            // A keyed literal is written out key by key, with `mixed` for a value that does not
            // resolve -- the key is there whatever goes in it. Anything else is what the value
            // resolves to, or nothing.
            ExprData::ArrayLiteral { elements, .. } => {
                ArrayWritten::Shape(match self.shape_of_literal(hir, hir.expr_list(*elements)) {
                    Some(written) => written,
                    None => self.described_array(hir, value)?,
                })
            }
            _ => ArrayWritten::Shape(self.described_array(hir, value)?),
        })
    }

    /// The one shape every value agrees on.
    ///
    /// `[]` beside the real value is kept out of the comparison and settled at the end: an empty
    /// array is one value of `array<int, Row>`, and no value of `array{id: int}`. Two values naming
    /// two shapes are refused -- see the module's all-or-nothing rule.
    pub(crate) fn agreed_shape(
        values: impl IntoIterator<Item = Option<ArrayWritten>>,
    ) -> Option<String> {
        let mut shape: Option<String> = None;
        let mut empty = false;
        for value in values {
            match value? {
                ArrayWritten::Null => {}
                ArrayWritten::Empty => empty = true,
                ArrayWritten::Shape(written) => match &shape {
                    Some(first) if *first != written => return None,
                    Some(_) => {}
                    None => shape = Some(written),
                },
            }
        }
        let shape = shape?;
        if empty && shape.starts_with("array{") {
            return None;
        }
        Some(shape)
    }

    /// What a returned value resolves to, when that is an array saying what it holds.
    ///
    /// `return $rows;` after a loop of `$rows[] = [...]` is where most of a real project's arrays
    /// come from, and the literal reading above sees none of them. Refused unless the answer is one
    /// array type that names its contents: a union, a nullable, `mixed` and the bare word are each
    /// a return this cannot describe without saying something the declaration did not.
    fn described_array(&self, hir: &FileHir, value: ExprId) -> Option<String> {
        let at = hir.expr(value).range().start();
        let path = phrost_body::value_path_of(hir, value)?;
        let held = self.resolve_path(at, hir, &path, FOLLOW_LIMIT)?;
        let held = Self::positions_as_a_list(self.refined_kinds(hir, held));
        let rendered = self.render_held(at, hir, &held, Naming::Qualified)?;
        let names_its_contents = [
            "array{",
            "array<",
            "list<",
            "non-empty-array<",
            "non-empty-list<",
        ]
        .iter()
        .any(|opening| rendered.starts_with(opening))
            || (rendered.ends_with("[]") && rendered != "mixed[]");
        let empty = matches!(rendered.as_str(), "array{}" | "[]");
        (names_its_contents
            && !empty
            && rendered.len() <= MOST_CHARACTERS
            && !Self::a_union(&rendered))
        .then_some(rendered)
    }

    /// `[$a, $b]` is a record keyed `0` and `1` to the resolver, which is right about the value and
    /// wrong for a docblock: a reader is promised a list, and `array{0: int, 1: int}` promises
    /// exactly two entries to every caller of a function that happened to return two.
    ///
    /// All the way down: a schema's `'indexes' => ['by_id' => ['id']]` is a record of lists.
    fn positions_as_a_list(held: Held) -> Held {
        let fields = match held {
            Held::Record(fields) => fields
                .into_vec()
                .into_iter()
                .map(|(key, value)| (key, Self::positions_as_a_list(value)))
                .collect::<Box<[_]>>(),
            Held::ListOf(inner) => {
                return Held::ListOf(Box::new(Self::positions_as_a_list(*inner)));
            }
            Held::MapOf { key, value } => {
                return Held::MapOf {
                    key,
                    value: Box::new(Self::positions_as_a_list(*value)),
                };
            }
            Held::Optional(inner) => {
                return Held::Optional(Box::new(Self::positions_as_a_list(*inner)));
            }
            other => return other,
        };
        let positional = fields
            .iter()
            .enumerate()
            .all(|(at, (key, _))| key.as_str() == at.to_string());
        // An empty record is `[]` itself, and a list of nothing renders as no type at all.
        if !positional || fields.is_empty() {
            return Held::Record(fields);
        }
        let mut values: Vec<Held> = Vec::new();
        for (_, value) in fields.into_vec() {
            if !values.contains(&value) {
                values.push(value);
            }
        }
        Held::ListOf(Box::new(Self::one_of(values)))
    }

    /// Whether rendered type text is a union at its top level -- a `|` outside every bracket.
    fn a_union(rendered: &str) -> bool {
        let mut depth = 0usize;
        for character in rendered.chars() {
            match character {
                '<' | '{' | '(' | '[' => depth += 1,
                '>' | '}' | ')' | ']' => depth = depth.saturating_sub(1),
                '|' if depth == 0 => return true,
                _ => {}
            }
        }
        false
    }

    /// `array{date: string, file: ?\App\File}` for one literal, or nothing when it is not a record.
    ///
    /// Every element has to be a literal key with a value: a bare element means the array is a
    /// list and not a record, a computed key names a slot this layer cannot identify, and a spread
    /// contributes keys from somewhere else entirely. Each of the three is a reason the literal
    /// says less than a shape would claim.
    fn shape_of_literal(&self, hir: &FileHir, elements: &[ExprId]) -> Option<String> {
        if elements.is_empty() || elements.len() > MOST_KEYS {
            return None;
        }

        let mut fields = Vec::with_capacity(elements.len());
        for &element in elements {
            let ExprData::ArrayElement {
                kind: ArrayElementKind::LiteralKey { name, .. },
                value,
                ..
            } = hir.expr(element)
            else {
                return None;
            };
            fields.push(format!(
                "{}: {}",
                phrost_ty::shape_key(name.as_str()),
                self.element_type(hir, *value)
            ));
        }
        Some(format!("array{{{}}}", fields.join(", ")))
    }

    /// What one element of the literal holds, resolved where it is written.
    ///
    /// `mixed` where resolution has no answer, which is the same word `@param` writes for a
    /// parameter nothing declares a type for: the key is *there*, written by the author, and the
    /// only thing in doubt is what goes in it. Dropping the key instead would state a shape the
    /// code contradicts, and declining the whole tag would throw away the keys that did resolve --
    /// on real code most of them do.
    fn element_type(&self, hir: &FileHir, value: ExprId) -> String {
        let at = hir.expr(value).range().start();
        phrost_body::value_path_of(hir, value)
            .and_then(|path| self.resolve_path(at, hir, &path, FOLLOW_LIMIT))
            .map(|held| Self::positions_as_a_list(self.refined_kinds(hir, held)))
            .and_then(|held| self.render_held(at, hir, &held, Naming::Qualified))
            .unwrap_or_else(|| "mixed".to_owned())
    }
}
