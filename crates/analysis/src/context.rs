//! Working out what a completion request is asking for.
//!
//! This reads the characters before the cursor, which is unlike everything else in this project and
//! is not a shortcut. Completion is asked for at the moment the code does *not* parse: `$this->` is
//! not an expression, `new ` is not a statement, and a half-typed name is not a name. The tree has
//! nothing to say about the cursor, so the answer has to come from the text.
//!
//! It stays strictly lexical. It decides which *kind* of thing is being asked for and what the
//! receiver was written as. It does not decide what a receiver's type is — that needs inference, and
//! a request whose receiver it cannot name honestly offers nothing rather than guessing.

#[cfg(test)]
use phrost_model::SymbolKind;
use phrost_model::{TextRange, TextSize};

mod receiver;

use self::receiver::*;
pub(crate) use self::receiver::{
    Receiver, ReceiverRoot, ReceiverStep, ScannedKey, StepKind, read_receiver,
};

/// What the cursor is asking to complete.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum CompletionContext {
    /// `$this->fi|`, `$repo->fi|`
    Member {
        receiver: Receiver,
        prefix: String,
        /// Whether the access being completed is the whole of a statement whose `;` is not written
        /// yet. See [`ends_a_statement`].
        whole_statement: bool,
    },
    /// `self::fi|`, `Repo::fi|`, `Repo::$fi|`
    StaticMember {
        receiver: Receiver,
        prefix: String,
        /// Whether the `$` of a static property has already been typed. It is part of what an
        /// offered item writes, so it has to be part of what the item replaces.
        dollar: bool,
        /// Whether the access being completed is the whole of a statement whose `;` is not written
        /// yet. See [`ends_a_statement`].
        whole_statement: bool,
    },
    /// `$orders.fo|` -- a statement written after the value it is about, where the value is all the
    /// statement holds.
    Postfix {
        receiver: Receiver,
        /// The value, up to its dot.
        value: TextRange,
        prefix: String,
    },
    /// `$re|` — a local variable or a superglobal.
    Variable { prefix: String },
    /// `function () use (|)` — a closure's capture list, where only a variable of the enclosing
    /// scope can stand.
    ///
    /// PHP's third `use`, and the one with no name in it at all: the file-level one takes a path,
    /// the one in a class body takes a trait, and this one takes variables. Apart from
    /// [`Self::Variable`] because the `$` need not have been typed yet -- the item writes it either
    /// way -- and because `$this` is not capturable.
    Capture {
        prefix: String,
        /// Whether the `$` of the name being typed is already there, which is how a person
        /// usually gets here: `use ($al|`. The item writes one, so it has to replace the one that
        /// was typed -- left out of the range, accepting `$alpha` wrote `use ($$alpha)`.
        dollar: bool,
        /// The names the list already holds. Capturing one twice is a fatal error, so offering it
        /// is offering a mistake -- the same rule named-argument completion follows.
        already: Vec<String>,
    },
    /// A bare name: after `new`, in a type position, anywhere a class can be written.
    Name { prefix: String, place: NamePlace },
    /// Inside a `use` statement, where only a fully-qualified path makes sense.
    Import { prefix: String },
    /// `$row[`, `$row['fi|` — inside a subscript, where the keys of a shape are what is legal.
    Key {
        receiver: Receiver,
        prefix: String,
        /// Whether a quote has already been typed, which decides whether accepting an item has to
        /// write one. `$row[` needs `'id'`; `$row['` needs `id`.
        quoted: bool,
    },
    /// `[$this, 'vali|']`, `[Repo::class, 'fi|']` -- the method a callable written as a pair names.
    ///
    /// The receiver is the pair's first element, read the way a receiver before an operator is, and
    /// only in the shapes goto already follows there: a bare variable, and a class named with
    /// `::class`. Offering a method that goto then cannot find again is two answers to one question.
    Callable {
        receiver: Receiver,
        prefix: String,
        /// Whether the class was named outright, so the pair reaches what `::` reaches rather than
        /// what `->` does: `[Repo::class, 'instanceMethod']` is not callable outside the class.
        statically: bool,
    },
}

/// What stands immediately before a bare name.
///
/// Lexical, and only a hint: it is the character the reader is already standing on, and what is
/// really legal at a position is the tree's answer. It exists to decide what is worth *asking* --
/// each of the two named places costs something a plain name position should not pay, a walk over
/// every call in the file or a list of keywords, and paying either on every letter typed is what
/// this avoids.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NamePlace {
    /// After a `(` or a `,`, where an argument goes -- so the callee's parameters belong in the list.
    ///
    /// `[1, ` ends in a comma too, and there the tree finds no argument and nothing is offered.
    Argument,
    /// After a `;`, a `{`, a `}`, or the opening tag, where a statement may start -- so the keywords
    /// that start one belong in the list.
    Statement,
    /// After `new`, where the only name that can stand is a class's.
    New,
    /// In an `implements` list, where only an interface can stand.
    Implements,
    /// After `extends`, where a class extends a class and an interface extends interfaces.
    ///
    /// Which of the two is decided by the keyword the declaration opened with, since PHP files them
    /// under one catalog kind apart.
    Extends { interface: bool },
    /// Inside an `#[...]`, where an attribute is a class.
    Attribute,
    /// Where a type is written, and which sort of place it is.
    ///
    /// The kinds are the same everywhere -- a class, an interface or an enum -- and the *keywords*
    /// are not, which is why the place travels: `void` describes a return and nothing else, and an
    /// enum's backing type is `int` or `string` and nothing else at all.
    Type(TypePlace),
    /// In a `use` written inside a class body, where only a trait can stand.
    ///
    /// Not [`crate::context::CompletionContext::Import`], though it is the same keyword: a
    /// file-level `use` names any of PHP's three tables and is anchored at the root, and this one
    /// names a trait and resolves relatively. Writing the qualified path an import wants produces
    /// `Ed\\Ed\\Timestamps` inside `namespace Ed`.
    UseTrait,
    /// After `instanceof`, where a class-like name stands and no value -- `null` there is a fatal
    /// error, so the words that fill [`Self::Anywhere`] are not offered.
    Instanceof,
    /// An operand, where an expression goes: a name, or one of the words that are values.
    Anywhere,
}

/// Which sort of type position the cursor is in.
///
/// Only the keywords differ between them; the names offered are the same three kinds everywhere.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TypePlace {
    /// A parameter's type, including a promoted constructor property's.
    Parameter,
    /// A return type, which is the only place `void`, `never` and `static` can be written.
    Return,
    /// A property's type, which is the one place `callable` is refused.
    Property,
    /// `enum Status: |`, which takes `int` or `string` and nothing else.
    EnumBacking,
    /// `catch (|)`, which takes a class and no keyword at all.
    Catch,
    /// A docblock's `@var`, `@param`, `@return` and their neighbours.
    Docblock,
}

impl NamePlace {
    fn of(trimmed: &str) -> Self {
        // The first statement of a file, which has no punctuation before it.
        if trimmed.ends_with("<?php") || trimmed.ends_with("<?") {
            return Self::Statement;
        }
        if ends_with_keyword(trimmed, "new") {
            return Self::New;
        }
        if ends_with_keyword(trimmed, "instanceof") {
            return Self::Instanceof;
        }
        // The declaration being written, read off the line the cursor is on. A class header is one
        // line in every style PHP is written in, and the keyword that opened it is what decides
        // whether `extends` takes a class or interfaces -- `interface A extends B` names an
        // interface, `class A extends B` a class.
        if let Some(place) = Self::in_a_class_header(trimmed) {
            return place;
        }
        if in_an_attribute(trimmed) {
            return Self::Attribute;
        }
        if let Some(place) = type_place(trimmed) {
            return Self::Type(place);
        }
        match trimmed.chars().last() {
            Some('(' | ',') => Self::Argument,
            Some(';' | '{' | '}') | None => Self::Statement,
            _ => Self::Anywhere,
        }
    }

    /// The place a class header puts the cursor in, when it is in one.
    ///
    /// Textual, like the rest of this scanner, and the list separators are what make it more than a
    /// keyword test: `implements A, B|` is still an implements list, and `extends A implements B|`
    /// has left the `extends` behind. So the *last* of the two keywords on the line decides, and a
    /// `{` means the header is over.
    fn in_a_class_header(trimmed: &str) -> Option<Self> {
        // Lowercased because PHP's keywords are: `Class Foo Implements Bar` runs.
        let line = trimmed.rsplit('\n').next()?.to_ascii_lowercase();
        let head = line.trim_start();
        let interface = head.starts_with("interface ");
        if !interface
            && !head.starts_with("class ")
            && !head.starts_with("abstract class ")
            && !head.starts_with("final class ")
            && !head.starts_with("readonly class ")
            && !head.starts_with("enum ")
        {
            return None;
        }
        // A brace ends the header, and everything after it is a body.
        let header = line.split('{').next()?;
        // Without a trailing space: the cursor may sit immediately after the keyword, which is
        // where the first letter of the first name goes.
        let implements = header.rfind(" implements");
        let extends = header.rfind(" extends");
        match (implements, extends) {
            (Some(at), Some(before)) if at > before => Some(Self::Implements),
            (Some(_), None) => Some(Self::Implements),
            (_, Some(_)) => Some(Self::Extends { interface }),
            (None, None) => None,
        }
    }

    /// Which top-level symbol kinds can stand here.
    ///
    /// Only `new` narrows it, and it narrows to one kind: `new strlen()`, `new PHP_EOL` and
    /// `new Countable()` are each a fatal error, so on a real project the catalog spends the whole
    /// list on rows nobody can accept -- with an empty prefix, measured, two hundred of them before
    /// the first class.
    ///
    /// Everywhere else the three tables are genuinely ambiguous: a bare name is a class, a function
    /// or a constant depending on what follows the cursor, and choosing between them from the
    /// characters before it is the guess this scanner refuses to make.
    ///
    /// Given to the index rather than kept here, so a position that can only take a class does not
    /// spend a completion's cap on rows it would only discard afterward -- see
    /// [`crate::completion::names::names`].
    pub(crate) fn kinds(self) -> phrost_view::NameKinds {
        match self {
            // An attribute is an ordinary class, and PHP constructs one to read it -- so both take
            // a class and nothing else. What the attribute's own kind adds is the ranking: the
            // classes that carry `#[Attribute]` are offered first.
            Self::New => phrost_view::NameKinds::ClassOnly,
            Self::Attribute => phrost_view::NameKinds::Attribute,
            // An enum implements interfaces too, and a trait cannot be implemented.
            Self::Implements => phrost_view::NameKinds::InterfaceOnly,
            Self::Extends { interface: true } => phrost_view::NameKinds::InterfaceOnly,
            // A class extends a class, and an enum extends nothing at all -- but the header is
            // being typed, so the keyword is what there is to go on.
            Self::Extends { interface: false } => phrost_view::NameKinds::ClassOnly,
            Self::UseTrait => phrost_view::NameKinds::TraitOnly,
            // An enum is backed by `int` or `string` and by nothing a project declares, so the
            // catalog has no answer here at all.
            Self::Type(TypePlace::EnumBacking) => phrost_view::NameKinds::Nothing,
            // A trait is not a type -- nothing is an instance of one -- and a function or a
            // constant is not a name that can stand here at all.
            Self::Type(_) | Self::Instanceof => phrost_view::NameKinds::TypeName,
            Self::Argument | Self::Statement | Self::Anywhere => phrost_view::NameKinds::Any,
        }
    }

    /// Whether a top-level name of this kind can stand here.
    #[cfg(test)]
    fn accepts(self, kind: SymbolKind) -> bool {
        self.kinds().accepts(kind)
    }
}

/// The sort of type position the cursor is in, when it is in one.
///
/// Textual, like the rest of this scanner, and deliberately narrow: every shape it claims is one
/// where PHP allows a type and nothing else, so a place it cannot be sure of keeps the list it had.
/// Bounded to the current statement for the reason every scan here is -- a request that is not one
/// of these must not pay for the search.
fn type_place(before: &str) -> Option<TypePlace> {
    let chunk = before.rsplit([';', '{', '}']).next()?;
    // A nullable marker and a union or intersection operator each leave the cursor exactly where it
    // was: still writing a type. `?` is stripped last, since `?int|` is written.
    let head = chunk
        .trim_end()
        .trim_end_matches(['?', '|', '&'])
        .trim_end();

    // `function f(): |`, `fn (): |`, and `enum Status: |` -- the three colons that introduce a type.
    if let Some(before_colon) = head.strip_suffix(':') {
        let before_colon = before_colon.trim_end();
        if before_colon.ends_with(')') && holds_keyword(chunk, "function") {
            return Some(TypePlace::Return);
        }
        if before_colon.ends_with(')') && holds_keyword(chunk, "fn") {
            return Some(TypePlace::Return);
        }
        // `enum Status: string` -- the backing type, and the only other colon a declaration writes.
        // A ternary's and a named argument's are both inside a statement that declares nothing.
        if declaration_line(chunk)
            .to_ascii_lowercase()
            .starts_with("enum ")
        {
            return Some(TypePlace::EnumBacking);
        }
        return None;
    }

    // Inside a parameter list that is still open, before the `$` that ends the type.
    if let Some(at) = open_bracket(head) {
        let opener = head[..at].trim_end();
        if ends_with_keyword(opener, "catch") {
            return Some(TypePlace::Catch);
        }
        if opens_a_parameter_list(opener) {
            // The parameter being written. Past its `$` or its `=` the type is finished, and what
            // comes next is a name or a default rather than anything this could complete.
            let current = head[at..].rsplit(',').next().unwrap_or_default();
            if !current.contains('$') && !current.contains('=') {
                return Some(TypePlace::Parameter);
            }
        }
        return None;
    }

    // A member declaration whose modifiers are written and whose type is not: `private readonly |`.
    // Refused the moment `function` or `const` appears, where what follows is a name rather than a
    // type -- and `const string KIND` is legal, so the two really are ambiguous there.
    let mut words = declaration_line(head).split_whitespace().peekable();
    words.peek().is_some().then_some(())?;
    words
        .all(is_a_member_modifier)
        .then_some(TypePlace::Property)
}

/// The line a declaration is being written on, with the opening tag taken off.
///
/// The tag is not a statement separator, so a declaration written on the same line as it -- which is
/// what a one-line probe and a short file both do -- would otherwise not look like the start of a
/// line at all. The same strip `in_use_statement` makes, for the same reason.
fn declaration_line(chunk: &str) -> &str {
    let line = chunk.rsplit('\n').next().unwrap_or(chunk).trim_start();
    line.strip_prefix("<?php").unwrap_or(line).trim_start()
}

/// The innermost bracket the text leaves open, if it leaves one open.
fn open_bracket(head: &str) -> Option<usize> {
    let at = head.rfind('(')?;
    (!head[at..].contains(')')).then_some(at)
}

/// Whether what stands before a `(` makes it a parameter list rather than a call.
///
/// Three spellings: `function (`, `fn (`, and `function name(` -- which is why the name is stripped
/// before the keyword is looked for. A method's modifiers sit further left and change nothing.
fn opens_a_parameter_list(head: &str) -> bool {
    if ends_with_keyword(head, "function") || ends_with_keyword(head, "fn") {
        return true;
    }
    let stripped = head.trim_end_matches(|ch: char| ch.is_alphanumeric() || ch == '_');
    stripped.len() < head.len() && ends_with_keyword(stripped.trim_end(), "function")
}

/// Whether a word is one of the modifiers a member declaration opens with.
///
/// `private(set)` and `public(get)` are PHP 8.4's asymmetric visibility, written as one word.
fn is_a_member_modifier(word: &str) -> bool {
    let word = word.split('(').next().unwrap_or(word);
    [
        "public",
        "protected",
        "private",
        "readonly",
        "static",
        "final",
        "abstract",
        "var",
    ]
    .iter()
    .any(|modifier| word.eq_ignore_ascii_case(modifier))
}

/// Whether the text holds this keyword as a word of its own.
fn holds_keyword(text: &str, keyword: &str) -> bool {
    text.split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .any(|word| word.eq_ignore_ascii_case(keyword))
}

/// Whether the cursor sits inside an `#[...]` that has not been closed.
///
/// The last line only, for the reason the class header is read there: an attribute list is written
/// on its own line above what it annotates, and a `#[` on an earlier line has been closed by the
/// time the cursor is here.
fn in_an_attribute(trimmed: &str) -> bool {
    let Some(line) = trimmed.rsplit('\n').next() else {
        return false;
    };
    let Some(at) = line.rfind("#[") else {
        return false;
    };
    let open = &line[at..];
    // `#[Route(path: |)]` is inside the attribute's *arguments*, which is an argument position like
    // any other -- the attribute's own name was finished two characters after the bracket.
    !open.contains(']') && !open.contains('(')
}

/// Whether the text ends in a keyword written as a word of its own.
///
/// The boundary is what makes it a keyword rather than the tail of a name: `$renew` ends in `new`
/// and is a variable. Case-insensitive, as PHP's keywords are -- `NEW Foo()` runs.
fn ends_with_keyword(trimmed: &str, keyword: &str) -> bool {
    let Some(head) = trimmed
        .len()
        .checked_sub(keyword.len())
        .and_then(|at| trimmed.is_char_boundary(at).then(|| trimmed.split_at(at)))
        .filter(|(_, tail)| tail.eq_ignore_ascii_case(keyword))
        .map(|(head, _)| head)
    else {
        return false;
    };

    !head
        .chars()
        .next_back()
        .is_some_and(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '$' | '\\'))
}

impl CompletionContext {
    /// Reads the text before `offset` to decide what is being asked for.
    pub(crate) fn at(text: &str, offset: TextSize) -> Option<Self> {
        let before = text.get(..usize::from(offset))?;
        let (prefix, before) = split_identifier(before);

        // A closure's capture list before the import check, because a `use (` broken onto its own
        // line starts one exactly as an import does -- and this is the only `use` with a `(`.
        if let Some(already) = captured_so_far(before) {
            return Some(Self::Capture {
                prefix: prefix.to_owned(),
                dollar: before.ends_with('$'),
                already,
            });
        }

        // A `use` line is decided by how it starts, not by what is under the cursor: the same
        // `App\Re` means a path to import there and a type reference anywhere else.
        if in_use_statement(before) {
            return Some(Self::Import {
                prefix: prefix.to_owned(),
            });
        }

        // `Repo::$fi` -- a static property, the one member written with a sigil. Ahead of the bare
        // `$` below, which would otherwise read the sigil as the start of a local and offer the
        // file's variables where only this class's statics can go.
        if let Some(head) = before.strip_suffix('$')
            && let Some(head) = head.trim_end().strip_suffix("::")
        {
            let (receiver, root_head) = read_receiver_from(head);
            return Some(Self::StaticMember {
                receiver,
                prefix: prefix.to_owned(),
                dollar: true,
                whole_statement: ends_a_statement(text, offset, root_head),
            });
        }

        // A `$` before the typed prefix means a variable, and it is checked before the access
        // operators: `$re` has no operator to find, and treating it as a name request offers classes
        // where only a local can go.
        if before.ends_with('$') {
            return Some(Self::Variable {
                prefix: prefix.to_owned(),
            });
        }

        // An attribute before the subscript, because `#[` ends in a bracket and reading it as one
        // offers the keys of a shape where an attribute's class goes.
        if in_an_attribute(before) {
            return Some(Self::Name {
                prefix: prefix.to_owned(),
                place: NamePlace::Attribute,
            });
        }

        if let Some(postfix) = Self::postfix(text, offset, before, prefix) {
            return Some(postfix);
        }

        // A subscript, before the operators: `$row['` ends in a quote and not in an operator, and
        // reading it as a name request offers every class in the project inside a string.
        let unquoted = before
            .strip_suffix('\'')
            .or_else(|| before.strip_suffix('"'));
        if let Some(head) = unquoted.unwrap_or(before).trim_end().strip_suffix('[') {
            return Some(Self::Key {
                receiver: read_receiver(head),
                prefix: prefix.to_owned(),
                quoted: unquoted.is_some(),
            });
        }

        if let Some((receiver, statically)) = callable_pair(before) {
            return Some(Self::Callable {
                receiver,
                prefix: prefix.to_owned(),
                statically,
            });
        }

        let trimmed = before.trim_end();
        if let Some(head) = trimmed.strip_suffix("::") {
            let (receiver, root_head) = read_receiver_from(head);
            return Some(Self::StaticMember {
                receiver,
                prefix: prefix.to_owned(),
                dollar: false,
                whole_statement: ends_a_statement(text, offset, root_head),
            });
        }
        // Nullsafe first: stripping `->` from `?->` leaves a stray `?` and the receiver is then
        // unreadable. Getting this order wrong is a real bug with a real history.
        let arrow = trimmed
            .strip_suffix("?->")
            .or_else(|| trimmed.strip_suffix("->"));
        if let Some(head) = arrow {
            let (receiver, root_head) = read_receiver_from(head);
            return Some(Self::Member {
                receiver,
                prefix: prefix.to_owned(),
                whole_statement: ends_a_statement(text, offset, root_head),
            });
        }

        Some(Self::Name {
            prefix: prefix.to_owned(),
            place: NamePlace::of(trimmed),
        })
    }

    /// `$orders.fo|`, where nothing else is in the statement. See `crate::completion::postfix`.
    fn postfix(text: &str, offset: TextSize, before: &str, prefix: &str) -> Option<Self> {
        let value = before.strip_suffix('.')?;
        if prefix.is_empty() || prefix.contains('\\') || value.ends_with(char::is_whitespace) {
            return None;
        }
        let (receiver, root_head) = read_receiver_from(value);
        if !ends_a_statement(text, offset, root_head) {
            return None;
        }
        let head = root_head?.len();
        let start = head + (value[head..].len() - value[head..].trim_start().len());
        Some(Self::Postfix {
            receiver,
            value: TextRange::new(TextSize::try_from(start).ok()?, TextSize::of(value)),
            prefix: prefix.to_owned(),
        })
    }

    /// The text an offered item replaces.
    ///
    /// Given explicitly rather than left to the client. A client that is not told computes the range
    /// from its own idea of a word, and PHP's names do not match it: for `\App\Nested\Rep` the
    /// client sees the word as `Rep`, replaces only that with the qualified name it was offered, and
    /// leaves `\App\Nested\App\Nested\Repo` in the file.
    pub(crate) fn replaced(&self, offset: TextSize) -> TextRange {
        let typed = TextSize::of(self.prefix());
        let sigil = TextSize::from(u32::from(self.sigil_typed()));
        TextRange::new(offset - typed - sigil, offset)
    }

    /// Whether a `$` the person typed stands before the prefix.
    ///
    /// It is offered back as part of the label, so it is part of what gets replaced. Every context
    /// by name rather than the ones that carry one: a capture list was not on the list of two this
    /// used to be, and its `$` was typed and then written again.
    fn sigil_typed(&self) -> bool {
        match self {
            Self::Variable { .. } => true,
            Self::StaticMember { dollar, .. } | Self::Capture { dollar, .. } => *dollar,
            Self::Member { .. }
            | Self::Postfix { .. }
            | Self::Name { .. }
            | Self::Import { .. }
            | Self::Key { .. }
            | Self::Callable { .. } => false,
        }
    }

    /// How much of the name has already been typed.
    pub(crate) fn prefix(&self) -> &str {
        match self {
            Self::Member { prefix, .. }
            | Self::StaticMember { prefix, .. }
            | Self::Postfix { prefix, .. }
            | Self::Variable { prefix }
            | Self::Name { prefix, .. }
            | Self::Capture { prefix, .. }
            | Self::Import { prefix }
            | Self::Key { prefix, .. }
            | Self::Callable { prefix, .. } => prefix,
        }
    }
}

/// The first element of a two-element array whose quoted second element the cursor is in.
///
/// `[$this, '` and `array($repo, '`, read backwards: a quote, a comma, a receiver, and the bracket
/// that opened the array. The bracket is what makes it the *first* element -- `[$a, $this, '` reads
/// `$this` and then finds a comma where the bracket should be.
///
/// Textual for the reason every receiver here is: the string is being typed, and the tree has no
/// literal for one whose quote is not closed yet.
fn callable_pair(before: &str) -> Option<(Receiver, bool)> {
    let head = before
        .strip_suffix('\'')
        .or_else(|| before.strip_suffix('"'))?;
    let head = head.trim_end().strip_suffix(',')?;
    let (mut receiver, opened) = read_receiver_from(head);
    let opened = opened?.trim_end();
    let array = opened.ends_with('[')
        || opened
            .strip_suffix('(')
            .is_some_and(|head| ends_with_keyword(head.trim_end(), "array"));
    if !array {
        return None;
    }

    let statically = match receiver.steps.as_slice() {
        [] => match receiver.root {
            ReceiverRoot::This | ReceiverRoot::Local(_) => false,
            _ => return None,
        },
        [
            ReceiverStep::Member {
                name,
                kind: StepKind::Constant,
                ..
            },
        ] if name.eq_ignore_ascii_case("class") => true,
        _ => return None,
    };
    receiver.steps.clear();
    Some((receiver, statically))
}

/// Splits the identifier immediately before the cursor from what precedes it.
///
/// A namespace separator is part of the prefix: someone typing `App\Re` has typed a qualified name,
/// and treating `Re` as the whole prefix would offer everything called `Re…` in the project.
fn split_identifier(before: &str) -> (&str, &str) {
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_alphanumeric() || *ch == '_' || *ch == '\\')
        .last()
        .map_or(before.len(), |(index, _)| index);

    (&before[start..], &before[..start])
}

/// The names a closure's `use (...)` list already holds, when the cursor is inside one.
///
/// The `(` is what tells this `use` from the other two: neither an import nor a trait use has one,
/// and nothing else in PHP writes the keyword before a parenthesis. Open, because a `)` between it
/// and the cursor means the list is finished and what follows is the closure's body.
fn captured_so_far(before: &str) -> Option<Vec<String>> {
    // The statement the cursor is in, which is as far back as any of this scanner looks -- and what
    // keeps the search for the bracket from walking the whole file on a request that is not one of
    // these, which is nearly all of them.
    let before = before.rsplit([';', '{', '}']).next()?;
    let at = before.rfind('(')?;
    if before[at..].contains(')') {
        return None;
    }
    if !ends_with_keyword(before[..at].trim_end(), "use") {
        return None;
    }
    // Every `$name` between the bracket and the cursor. The one being typed has no `$` yet, so
    // nothing here can swallow it.
    let mut already = Vec::new();
    let mut rest = &before[at..];
    while let Some(sigil) = rest.find('$') {
        let tail = &rest[sigil + 1..];
        let end = tail
            .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .unwrap_or(tail.len());
        if end > 0 {
            already.push(tail[..end].to_owned());
        }
        rest = &tail[end..];
    }
    Some(already)
}

/// Whether the cursor's line is a `use` statement.
///
/// The line, not the file: a `use` inside a class body imports a trait, and its own line still
/// starts with the keyword. Which of the two it is takes the tree to say, so the split is made
/// where the view is -- see the dispatch in `crate::completion`.
fn in_use_statement(before: &str) -> bool {
    before
        .rsplit(['\n', ';', '{', '}'])
        .next()
        .is_some_and(|line| {
            // The opening tag is not a statement separator, so a `use` written on the same line as
            // it would otherwise not look like the start of a line at all.
            let line = line
                .trim_start()
                .strip_prefix("<?php")
                .unwrap_or(line)
                .trim_start();
            line.strip_prefix("use ")
                .or_else(|| line.strip_prefix("use\t"))
                .is_some()
        })
}

#[cfg(test)]
mod tests;
