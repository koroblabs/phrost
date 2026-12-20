//! A receiver written before a `->` or `::`, read backwards from the cursor, and the arguments,
//! keys and literals written along its chain.

use super::*;

/// A receiver written before a `->` or `::`, read backwards from the cursor.
///
/// Backwards and lexically, not from the tree: at the moment someone asks for completions,
/// `$this->repo->` is not an expression, so there is nothing parsed to look at. The characters
/// before the cursor are all there is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Receiver {
    pub(crate) root: ReceiverRoot,
    /// Applied to the root in written order.
    pub(crate) steps: Vec<ReceiverStep>,
}

impl Receiver {
    fn unknown() -> Self {
        Self {
            root: ReceiverRoot::Unknown,
            steps: Vec::new(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum ReceiverRoot {
    /// `$this` or `static`. Kept apart from `self` because only these two say what the value *is*,
    /// which is what an `instanceof` guard proves.
    This,
    /// `self`.
    SelfClass,
    Parent,
    /// A variable, without its `$`.
    Local(String),
    /// A written class name, exactly as it was written.
    ///
    /// With its leading separator when there was one, because that is not decoration: `\Drupal` is
    /// absolute and `Drupal` inside `namespace Drupal\app_core;` is `Drupal\app_core\Drupal`. This
    /// used to be stored stripped, and every completion after `\Drupal::` -- 256 sites in one
    /// project's own code -- offered nothing while the same class reached through an import offered
    /// everything. See `NameAnchor::of`, which is now the one place the three spellings are read.
    Class(String),
    /// A free function's result: `reset($rows)->`, `array_pop($queue)?->`, `make_thing()->`.
    ///
    /// The name as written, with whatever leading separator it had -- the same reason
    /// [`Self::Class`] keeps one. The arguments travel because what some of these functions return
    /// is decided by what they were given: `reset($rows)` is a `Row` only because `$rows` holds
    /// them.
    ///
    /// As **written** and not as literals, unlike a [`ReceiverStep::Member`]'s: what settles one of
    /// these is nearly always a plain `$local`, which is not a literal at all, and the reader that
    /// wants a literal reads the same text.
    Function {
        name: String,
        arguments: Vec<Box<str>>,
    },
    /// Something this scanner cannot read: a parenthesized expression that names no class, an
    /// invoked callable, a chain through an element of a call's result. A deliberate miss rather
    /// than a guess.
    Unknown,
}

/// A written index, as far as characters can identify the slot -- see `ChainKey`, which this
/// becomes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum ScannedKey {
    Literal(String),
    /// The local's name, without its `$`.
    Variable(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum ReceiverStep {
    /// `->name` or `::name`.
    Member {
        name: String,
        kind: StepKind,
        /// The arguments a call was written with, as far as text can say -- one entry per position,
        /// and `None` for a slot this cannot read.
        ///
        /// Read because for some methods an argument *is* part of the type: `getStorage('node')` and
        /// `getStorage('user')` hand back different classes. Empty for anything that is not a call,
        /// and for a call whose list nothing here can make sense of.
        arguments: Vec<Option<Box<str>>>,
    },
    /// `(...)` on a value rather than on a name: `$handler()` calls the object's `__invoke`.
    Invoked,
    /// `[...]`, carrying the key when it was written as a literal.
    ///
    /// The key matters twice over. A *literal* is what a shape is keyed by -- `array{app:
    /// Application}` indexed by `app` is not what it holds "in general". A *variable* names no
    /// shape key and still identifies the slot, which is what lets a guard written about
    /// `$rows[$id]` narrow the read below it. `None` for a key that is neither, where the element
    /// type is all anyone can say.
    Element(Option<ScannedKey>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StepKind {
    /// `->name` -- an instance property.
    Property,
    /// `::$name` -- a static property, which is the one member spelled with its sigil.
    StaticProperty,
    /// `::name` -- a class constant or an enum case. The text cannot tell them apart and neither
    /// declaration is written with a sigil, so both are tried.
    Constant,
    /// `->name(...)` or `::name(...)`.
    MethodReturn,
}

/// Reads the receiver written immediately before a `->` or `::`.
///
/// Walks backwards a segment at a time: an identifier, then whatever is applied to it -- a call's
/// argument list, any number of subscripts -- then optionally an access operator. The first segment
/// with no operator before it is the root.
pub(crate) fn read_receiver(before: &str) -> Receiver {
    read_receiver_from(before).0
}

/// The same, and the text left of the identifier the root was written as.
///
/// The head is the other half of "does a `;` belong here", and this walk is the only thing that
/// knows it: everything else in this file reads backwards from the cursor a token at a time, and
/// where the *expression* started is what the walk works out on the way.
///
/// `None` for a receiver nothing here could read -- there is then no root, so there is no text
/// before one either, and saying "the statement starts here" about an unreadable expression is the
/// guess this scanner refuses to make.
pub(super) fn read_receiver_from(before: &str) -> (Receiver, Option<&str>) {
    read_receiver_within(before, 0)
}

/// How many brackets deep [`regrouped_receiver`] may follow a receiver into.
///
/// `((($row)))` is written by nobody and a half-typed line can hold any number of them, so this is
/// a bound on a walk over text rather than a judgement about PHP -- the walk is on the keystroke
/// path and its input is whatever is in the buffer.
pub(super) const NESTED_BRACKETS: u8 = 8;

pub(super) fn read_receiver_within(before: &str, depth: u8) -> (Receiver, Option<&str>) {
    let mut head = before;
    let mut steps = Vec::new();

    loop {
        head = head.trim_end();

        // What is applied to the identifier about to be read, collected right to left: any number
        // of subscripts, then at most one argument list.
        //
        // At most one, and it has to be the innermost, because that is the only shape whose parts
        // this can name. `$repo->all()[0]` is a call and then an element of what it returned;
        // `$handlers['a']()` invokes whatever the element holds, and what that is is written
        // nowhere near the cursor. So reading the argument list ends the collection, and a `]` or a
        // second `(` left of it leaves an identifier that does not parse as a name -- which is the
        // deliberate miss.
        let mut elements = Vec::new();
        let mut called = false;
        let mut arguments = Vec::new();
        // The text inside a trailing `(...)`, kept because until the identifier left of it is read
        // there is no telling an argument list from a parenthesised expression -- and one shape of
        // the second names its own type. See below.
        let mut grouped = None;
        loop {
            head = head.trim_end();
            if let Some(rest) = head.strip_suffix(']') {
                let Some((before_bracket, key)) = split_subscript(rest) else {
                    return (Receiver::unknown(), None);
                };
                elements.push(literal_key(key));
                head = before_bracket;
                continue;
            }
            if head.ends_with(')') {
                // Unbalanced, or a `)` inside a string this scanner cannot see into.
                let Some((rest, written)) = skip_arguments(head) else {
                    return (Receiver::unknown(), None);
                };
                called = true;
                arguments = literal_arguments(written);
                grouped = Some(written);
                head = rest;
            }
            break;
        }

        let (name, rest) = split_trailing_identifier(head);
        if name.is_empty() {
            // Nothing named left of the parentheses, so they were not an argument list: this is a
            // parenthesised expression. `(new Foo())->` names its own class outright, and 42 sites
            // of the reference project's own code are written that way.
            if let Some(class) = grouped.and_then(|inside| {
                instantiated_class(inside)
                    .or_else(|| closure_literal(inside).then(|| "\\Closure".to_owned()))
            }) {
                steps.extend(elements.into_iter().map(ReceiverStep::Element));
                steps.reverse();
                return (
                    Receiver {
                        // The written class name, exactly as a static receiver gives: what separates
                        // `Foo::` from `(new Foo())->` is the operator, and the steps and the
                        // completion context both already carry it. And as a static receiver reads
                        // the three relative names: `(new static())->` is an instance of the class
                        // the code runs as, where a class called `static` resolved to nothing and
                        // the list was empty while goto answered.
                        root: root_of(&class),
                        steps,
                    },
                    Some(head),
                );
            }
            // Otherwise what is inside the parentheses is itself a receiver, and this walk is what
            // reads one. `(clone $row)->`, `($rows |> head(...))->`, `(self::of($id))->` -- the
            // value of each is the value of its last operand, and unlike the rest of this scanner's
            // input that text is *complete*, so reading it costs nothing but the call.
            if let Some(inside) = grouped.and_then(|written| regrouped_receiver(written, depth)) {
                steps.extend(elements.into_iter().map(ReceiverStep::Element));
                steps.reverse();
                let mut written = inside.steps;
                written.extend(steps);
                return (
                    Receiver {
                        root: inside.root,
                        steps: written,
                    },
                    Some(head),
                );
            }
            return (Receiver::unknown(), None);
        }

        let rest = rest.trim_end();
        // PHP 8.4's `new Foo()->method()`, which is the same expression as `(new Foo())->method()`
        // with the parentheses the language stopped requiring. Read here rather than in the branch
        // above because the shapes part company at exactly this point: with the parentheses nothing
        // is named left of them, and without them the class *is* the trailing identifier -- so that
        // branch never sees this one and this one falls through to "a name with `new ` left of it",
        // which is no operator and so a deliberate miss.
        //
        // 111 sites in the reference project's own modules and 220 in Symfony, against 42 for the
        // parenthesised spelling -- a project on 8.4 stops writing the older one.
        if called && !name.starts_with('$') && ends_with_keyword(rest, "new") {
            steps.extend(elements.into_iter().map(ReceiverStep::Element));
            steps.reverse();
            return (
                Receiver {
                    root: root_of(name),
                    steps,
                },
                Some(head),
            );
        }
        // Which operator it was decides what kind of member the name can be, and `::` is the one
        // that is not a property: `Suit::Hearts` is an enum case and `Foo::BAR` a constant, both
        // written exactly like a property and neither stored as one.
        let operator = rest
            .strip_suffix("?->")
            .or_else(|| rest.strip_suffix("->"))
            .map(|head| (head, false))
            .or_else(|| rest.strip_suffix("::").map(|head| (head, true)));

        // Everything is pushed in reverse written order and turned round once at the end, so the
        // subscripts -- already collected right to left -- go in before the name they were applied
        // to.
        steps.extend(elements.into_iter().map(ReceiverStep::Element));

        match operator {
            Some((remaining, double_colon)) => {
                steps.push(ReceiverStep::Member {
                    // Without the sigil, which is how every member is stored: `$` is part of how a
                    // static property is written, not part of what it is called.
                    name: name.trim_start_matches('$').to_owned(),
                    kind: match (called, double_colon, name.starts_with('$')) {
                        (true, _, _) => StepKind::MethodReturn,
                        (false, false, _) => StepKind::Property,
                        (false, true, true) => StepKind::StaticProperty,
                        (false, true, false) => StepKind::Constant,
                    },
                    arguments: std::mem::take(&mut arguments),
                });
                head = remaining;
            }
            None => {
                // No operator before it, so this segment is the root.
                if called {
                    // `$handler()->` is a value being invoked, which PHP answers with the object's
                    // `__invoke`. A bare `helper()->` is a *function's* result, looked up by name
                    // rather than by class -- and a different root, because nothing about it is a
                    // class the scanner can name.
                    if !name.starts_with('$') {
                        steps.reverse();
                        return (
                            Receiver {
                                root: ReceiverRoot::Function {
                                    name: name.to_owned(),
                                    arguments: written_arguments(grouped.unwrap_or_default()),
                                },
                                steps,
                            },
                            Some(rest),
                        );
                    }
                    steps.push(ReceiverStep::Invoked);
                }
                steps.reverse();
                return (
                    Receiver {
                        root: root_of(name),
                        steps,
                    },
                    Some(rest),
                );
            }
        }
    }
}

pub(super) fn root_of(name: &str) -> ReceiverRoot {
    match name {
        "$this" | "static" => ReceiverRoot::This,
        "self" => ReceiverRoot::SelfClass,
        "parent" => ReceiverRoot::Parent,
        _ => match name.strip_prefix('$') {
            Some(local) => ReceiverRoot::Local(local.to_owned()),
            // Kept whole, separator included: see [`ReceiverRoot::Class`].
            None => ReceiverRoot::Class(name.to_owned()),
        },
    }
}

/// Splits a trailing `[...]` into the text before it and what was written inside.
///
/// `rest` is the text with the closing bracket already taken off. `None` when the brackets do not
/// balance, which is a half-written line rather than something to guess at.
pub(super) fn split_subscript(rest: &str) -> Option<(&str, &str)> {
    let at = opening_bracket(rest, b'[', b']', 1)?;
    Some((&rest[..at], &rest[at + 1..]))
}

/// Where the bracket that `depth` closings of `close` are waiting on opens, walking right to left
/// and over every quoted string on the way.
///
/// Over strings, because a bracket inside one is text: `$out->write('dump([')->indent()` read the
/// `(` of the string as where the call's arguments began, took `dump` for the method, and offered
/// nothing at the `->` after it. A quote preceded by an odd number of backslashes is escaped and
/// not the end of the string. `None` when the brackets or the quotes do not balance -- a line still
/// being written, which is not something to guess about.
fn opening_bracket(text: &str, open: u8, close: u8, mut depth: u32) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = bytes.len();
    while at > 0 {
        at -= 1;
        match bytes[at] {
            quote @ (b'\'' | b'"') if !escaped(bytes, at) => {
                // The opening quote of the same kind, unescaped.
                loop {
                    at = at.checked_sub(1)?;
                    if bytes[at] == quote && !escaped(bytes, at) {
                        break;
                    }
                }
            }
            byte if byte == close => depth += 1,
            byte if byte == open => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether the character at `at` follows an odd run of backslashes.
fn escaped(bytes: &[u8], at: usize) -> bool {
    bytes[..at]
        .iter()
        .rev()
        .take_while(|&&byte| byte == b'\\')
        .count()
        % 2
        == 1
}

/// The key a subscript names, when it names one a shape could match.
///
/// A quoted string or a plain integer. Anything else -- a variable, a constant, an expression --
/// reaches a slot this scanner cannot identify, and saying so is what makes the element type the
/// answer instead of a wrong field.
pub(super) fn literal_key(inside: &str) -> Option<ScannedKey> {
    let key = inside.trim();
    for quote in ['\'', '"'] {
        if let Some(unquoted) = key.strip_prefix(quote).and_then(|k| k.strip_suffix(quote))
            && !unquoted.contains(quote)
        {
            return Some(ScannedKey::Literal(unquoted.to_owned()));
        }
    }
    if let Some(name) = key.strip_prefix('$')
        && !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !name.as_bytes()[0].is_ascii_digit()
    {
        return Some(ScannedKey::Variable(name.to_owned()));
    }
    key.chars()
        .all(|ch| ch.is_ascii_digit())
        .then(|| ScannedKey::Literal(key.to_owned()))
        .filter(|key| !matches!(key, ScannedKey::Literal(text) if text.is_empty()))
}

/// The class a parenthesised `new` expression instantiates, without a leading separator.
///
/// `(new Foo())->`, `(new Foo)->` and `(new \App\Foo($a, $b))->` all name `Foo`; everything else
/// inside parentheses is `None`, which keeps the scanner's rule -- a deliberate miss rather than a
/// guess. Two shapes are refused on purpose and both would be guesses: `new $class()` names a class
/// this cannot read, and `new class { ... }` has no name at all.
pub(super) fn instantiated_class(inside: &str) -> Option<String> {
    let rest = inside.trim().strip_prefix("new")?;
    // `new` has to be the whole word: `newFoo()` is a function call.
    if !rest.starts_with(|ch: char| ch.is_whitespace()) {
        return None;
    }
    let rest = rest.trim_start();
    let end = rest
        .char_indices()
        .find(|(_, ch)| !(ch.is_alphanumeric() || matches!(ch, '_' | '\\')))
        .map_or(rest.len(), |(index, _)| index);
    let (name, after) = rest.split_at(end);
    // An argument list may follow and nothing else may: `new Foo()[0]` does not parse, and
    // `new Foo() + 1` is an expression whose type is not the class.
    if !after.trim_start().is_empty() && !after.trim_start().starts_with('(') {
        return None;
    }
    let bare = name.trim_start_matches('\\');
    (!bare.is_empty() && bare != "class").then(|| name.to_owned())
}

/// Whether a parenthesised expression is a closure literal, whose value is a `Closure` whatever
/// it returns: `(fn () => get_object_vars($this))->call($object)` and
/// `(function () { ... })->bindTo($scope)` are how PHP reaches another object's privates, and
/// [`regrouped_receiver`] refuses a closure for the right reason -- its value is not the expression
/// after the `=>` -- and so offered nothing at all, where goto, reading the tree, went to
/// `Closure::call`.
pub(super) fn closure_literal(inside: &str) -> bool {
    let text = inside.trim_start();
    let text = text
        .strip_prefix("static")
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .map_or(text, str::trim_start);
    ["fn", "function"].iter().any(|keyword| {
        text.strip_prefix(keyword)
            .is_some_and(|rest| rest.trim_start().starts_with(['(', '&']))
    })
}

/// The receiver a parenthesised expression is, when its value is one this walk can name.
///
/// The value of `(clone $row)` is `$row`'s, of `($x = of($id))` is the call's, and of
/// `($rows |> head(...))` is the pipe's call -- in each the trailing operand *is* the value, which
/// is the assumption the whole backwards walk is built on. What is refused is where that assumption
/// stops holding:
///
/// * a **choice** -- `?:`, `??`, `? :` -- whose value is either operand and whose honest answer is
///   a union this vocabulary has one slot for. Detected as a `?` at depth zero that is not a `?->`,
///   which catches all three spellings at once.
/// * a **closure**, whose value is the `Closure` and not the expression after the `=>`.
/// * `yield`, `print` and `throw`, each of which hands back something other than what follows it.
/// * `new`, which [`instantiated_class`] above has already had its say about -- and refused for a
///   reason: `new $class()` constructs whatever the *variable names*, so reading it as this walk
///   reads everything else makes it the invocation of a local, which is a different expression
///   with a different answer.
///
/// Everything else is left to the walk. A binary operator between two objects is not PHP, so
/// `($a . $b)->` and `($n + 1)->` do not occur -- and where one is written anyway the walk reads
/// the trailing operand and the index has no member to offer for it, which is the miss it would
/// have been either way.
pub(super) fn regrouped_receiver(written: &str, depth: u8) -> Option<Receiver> {
    let trimmed = written.trim();
    if depth >= NESTED_BRACKETS || trimmed.is_empty() || holds_a_choice(trimmed) {
        return None;
    }
    let opening = trimmed
        .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .next()
        .unwrap_or_default();
    if matches!(
        opening,
        "fn" | "function" | "static" | "new" | "yield" | "print" | "throw"
    ) {
        return None;
    }
    let receiver = read_receiver_within(trimmed, depth + 1).0;
    (receiver.root != ReceiverRoot::Unknown).then_some(receiver)
}

/// Whether a `?` stands at depth zero -- a ternary, an `?:` or a `??`, all of which are a choice.
///
/// A `?->` is not one: it is a member access that may not happen, and what it is applied to is
/// still the single value this walk reads. Nested parentheses and brackets are skipped, so the `?`
/// of `foo($a ?: $b)` belongs to the call and not to what the call's result is.
pub(super) fn holds_a_choice(written: &str) -> bool {
    let bytes = written.as_bytes();
    let mut depth = 0_i32;
    for (index, ch) in written.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '?' if depth == 0 && bytes.get(index + 1..index + 3) != Some(b"->") => return true,
            _ => {}
        }
    }
    false
}

/// The text before a trailing `(...)`, or `None` when the parentheses do not balance.
pub(super) fn skip_arguments(head: &str) -> Option<(&str, &str)> {
    let inside = head.strip_suffix(')')?;
    let at = opening_bracket(inside, b'(', b')', 1)?;
    Some((&head[..at], &inside[at + 1..]))
}

/// The arguments a call was written with, as far as text can say.
///
/// Read because for some methods an argument *is* part of the type: `getStorage('node')` and
/// `getStorage('user')` hand back different classes, and `$container->get(Repo::class)` hands back
/// whatever the argument named. A chain is the one place nothing else can say -- the statement being
/// typed does not parse, so there is no expression to read the arguments off.
///
/// One entry per position, and `None` for a slot this cannot read. A named argument makes every slot
/// unreadable rather than only its own: naming one moves what the positions mean, and guessing which
/// is worse than saying nothing.
/// Each argument as it was written, trimmed, in position order.
///
/// Whole text rather than the literals beside it: the arguments that settle a free function's
/// return are written as `$rows`, which is no literal, and a reader wanting a literal has the same
/// characters to read.
pub(super) fn written_arguments(written: &str) -> Vec<Box<str>> {
    split_arguments(written)
        .into_iter()
        .map(|part| Box::from(part.trim()))
        .collect()
}

pub(super) fn literal_arguments(written: &str) -> Vec<Option<Box<str>>> {
    let mut found = Vec::new();
    for part in split_arguments(written) {
        let part = part.trim();
        if names_a_parameter(part) {
            return Vec::new();
        }
        found.push(literal_argument(part));
    }
    found
}

/// Whether an argument was written under a parameter's name: `id: Foo::class`.
///
/// A single colon, and not the `::` of a class constant, which is what nearly every argument this
/// reads is written with.
pub(super) fn names_a_parameter(part: &str) -> bool {
    let mut chars = part.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        match ch {
            ':' if chars.peek().is_some_and(|(_, next)| *next == ':') => {
                chars.next();
            }
            ':' => return !part[..at].trim().is_empty(),
            '\'' | '"' | '(' | '[' => return false,
            _ => {}
        }
    }
    false
}

/// One argument, when it is a string this layer can read.
///
/// A quoted string or the class a `::class` names -- both are strings at runtime, and the two uses
/// cannot collide for the reason the body's own reader gives: a catalog has no key spelled like a
/// class.
pub(super) fn literal_argument(part: &str) -> Option<Box<str>> {
    if let Some(name) = part.strip_suffix("::class") {
        let name = name.trim();
        return (!name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '\\')))
        .then(|| name.trim_start_matches('\\').into());
    }
    for quote in ['\'', '"'] {
        if let Some(rest) = part.strip_prefix(quote)
            && let Some(inner) = rest.strip_suffix(quote)
            // An escape means the text is not the value, and this reader does not decode them.
            && !inner.contains('\\')
            && !inner.contains(quote)
        {
            return Some(inner.into());
        }
    }
    None
}

/// An argument list split at its top-level commas.
///
/// Nesting and quotes are stepped over, because a comma inside either belongs to it: `f(g(1, 2))` is
/// one argument and `f('a, b')` is one string.
pub(super) fn split_arguments(written: &str) -> Vec<&str> {
    if written.trim().is_empty() {
        return Vec::new();
    }
    let mut parts = Vec::new();
    let mut depth = 0_u32;
    let mut quote = None;
    let mut start = 0;
    for (at, ch) in written.char_indices() {
        match (quote, ch) {
            (Some(open), ch) if ch == open => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(ch),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth = depth.saturating_sub(1),
            (None, ',') if depth == 0 => {
                parts.push(&written[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&written[start..]);
    parts
}

/// Splits a trailing identifier — including a leading `$` or `\` — from what precedes it.
pub(super) fn split_trailing_identifier(head: &str) -> (&str, &str) {
    let start = head
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_alphanumeric() || matches!(ch, '_' | '\\' | '$'))
        .last()
        .map_or(head.len(), |(index, _)| index);

    (&head[start..], &head[..start])
}

/// Whether the access being completed is the whole of a statement whose `;` has not been written.
///
/// Two questions, and both have to answer yes. What stands left of the receiver's root has to be a
/// place a statement may begin -- a `;`, a brace, the opening tag -- which rules out `$x = $repo->`,
/// `return $repo->`, `if ($repo->` and `f($repo->` in one test, since each of those puts something
/// else there. And what stands right of the cursor has to be the end of the line and then the start
/// of something new, which rules out a `;` already written, a chain continued on the next line, and
/// a closing `)` the access is an argument to.
///
/// Deliberately narrow. A `;` written where one does not belong makes the buffer invalid and is
/// deleted by hand every single time, so anything this cannot read -- a trailing comment, a `?>`, a
/// second statement on the same line -- is answered no. `$repo->m() or die()` is why the word after
/// the cursor is checked as well: PHP's word operators continue an expression across a line break.
///
/// `root_head` is `None` for a receiver [`read_receiver_from`] could not read, and an unreadable
/// expression is never claimed to be a whole statement.
pub(super) fn ends_a_statement(text: &str, offset: TextSize, root_head: Option<&str>) -> bool {
    if root_head.map(NamePlace::of) != Some(NamePlace::Statement) {
        return false;
    }
    let Some(after) = text.get(usize::from(offset)..) else {
        return false;
    };

    // Nothing else on the line. A `;`, a `)`, a `,` or a comment all land here, and each of them
    // means the access is part of something already written rather than the whole of it.
    let rest_of_line = after.split('\n').next().unwrap_or(after);
    if !rest_of_line.trim().is_empty() {
        return false;
    }

    // What comes next has to start something new rather than continue this. A name, a variable or a
    // closing brace do; an operator on the next line -- `->`, `?->`, `::`, `+`, `.` -- does not, and
    // is the shape a chain broken over several lines has.
    let next = after.trim_start();
    match next.chars().next() {
        None | Some('}') | Some('$') => true,
        Some(ch) if ch.is_alphabetic() || ch == '_' || ch == '\\' => !continues_an_expression(next),
        Some(_) => false,
    }
}

/// Whether the text starts with one of PHP's word-spelled operators.
///
/// They are the one way an expression carries on into something that otherwise reads as the start of
/// a statement, and a `;` written in front of one is a syntax error.
pub(super) fn continues_an_expression(next: &str) -> bool {
    let word = next
        .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .next()
        .unwrap_or(next);
    ["and", "or", "xor", "instanceof"]
        .iter()
        .any(|operator| word.eq_ignore_ascii_case(operator))
}
