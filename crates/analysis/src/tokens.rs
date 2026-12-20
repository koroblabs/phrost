//! What the index can say about a colour that the tree could not.
//!
//! The token layer is deliberately syntactic: it answers from one file, so a buffer opened while
//! the project is still indexing is coloured at once. The price is that every class-like name in
//! use is a `class` -- an interface, a trait and an enum are written exactly like one -- and that
//! `Status::Draft` is a `property`, because `Foo::BAR` is a class constant or an enum case and
//! only the declaration says which.
//!
//! This is the second half, and it is a *refinement* rather than a second painter: the tokens are
//! the syntax layer's, and each one the index has something to say about is rewritten in place. A
//! name that resolves to nothing keeps the colour it had, which is what makes an unindexed project
//! behave exactly as it did before rather than losing its colours while it waits.

use phrost_model::{TextRange, TextSize};
use phrost_syntax_features::tokens::{SemanticToken, TokenKind, TokenModifiers, tokens};
use phrost_view::{ClassKind, IndexView, twig::TwigPaint};

/// Every name in `text`, with the kinds the index can settle settled.
pub fn semantic_tokens(view: &IndexView<'_>, text: &str) -> Vec<SemanticToken> {
    let mut painted = tokens(text);
    let mut enums = Vec::new();

    // The names first, because what a `Foo::BAR` is depends on what `Foo` is.
    for reference in view.name_references() {
        // A docblock's names are already types, and `@see` is the type colour too.
        if reference.in_docblock {
            continue;
        }
        let Some(resolved) = &reference.resolved else {
            continue;
        };
        let Some(kind) = view.class_kind(resolved.as_str()) else {
            continue;
        };
        let refined = match kind {
            ClassKind::Interface => TokenKind::Interface,
            ClassKind::Enum => TokenKind::Enum,
            // A trait is class-like and the protocol has no name for it, so the syntax layer's
            // answer is already the best one there is.
            ClassKind::Class | ClassKind::Trait => continue,
        };
        // The written path may be qualified, and the token covers its last segment: the prefix is
        // a namespace and has its own. So the two are paired by where they *end*.
        let Some(token) = painted.iter_mut().find(|token| {
            token.kind == TokenKind::Class && token.range.end() == reference.range.end()
        }) else {
            continue;
        };
        token.kind = refined;
        if refined == TokenKind::Enum {
            enums.push(token.range);
        }
    }

    // `self::Draft` inside the enum that declares it: the receiver is a keyword rather than a
    // name, so no reference above covers it -- and it is how an enum names its own cases.
    let receivers: Vec<_> = painted
        .iter()
        .filter(|token| token.kind == TokenKind::Keyword)
        .map(|token| token.range)
        .filter(|range| {
            matches!(
                text.get(usize::from(range.start())..usize::from(range.end())),
                Some("self" | "static")
            )
        })
        .collect();
    for range in receivers {
        let enclosing = view
            .enclosing_class(range.start())
            .and_then(|fqn| view.class_kind(fqn.as_str()));
        if enclosing == Some(ClassKind::Enum) {
            enums.push(range);
        }
    }

    settle_cases(&mut painted, &enums);
    over_templates(&mut painted, view, text);
    painted
}

/// Draws the tags of every template the file writes over what the syntax painted there.
///
/// Only the index knows which strings are templates -- a heredoc labelled `TWIG`, and a string a
/// framework's inline element renders, in any quotes -- so the tags are added here, and the markup
/// around them keeps the colours the syntax layer gave it. A token the tags overlap is cut around
/// them rather than dropped: `href="{{ url }}"` keeps its quotes in the string colour.
fn over_templates(painted: &mut Vec<SemanticToken>, view: &IndexView<'_>, text: &str) {
    let tags = view.embedded_twig_paint();
    if tags.is_empty() {
        return;
    }
    let mut drawn = Vec::with_capacity(tags.len());
    for (range, kind) in tags {
        let kind = match kind {
            TwigPaint::Delimiter | TwigPaint::Keyword => TokenKind::Keyword,
            TwigPaint::Variable => TokenKind::Variable,
            TwigPaint::Attribute => TokenKind::Property,
            TwigPaint::Method => TokenKind::Method,
            TwigPaint::Function => TokenKind::Function,
            TwigPaint::String => TokenKind::Str,
            TwigPaint::Number => TokenKind::Number,
            TwigPaint::Comment => TokenKind::Comment,
        };
        for line in lines_of(text, range) {
            drawn.push(SemanticToken {
                range: line,
                kind,
                modifiers: TokenModifiers::default(),
            });
        }
    }
    // Found by position, as `fitted_around` finds its claims: the tags do not overlap one another.
    drawn.sort_by_key(|token| token.range.start());
    let mut kept = Vec::with_capacity(painted.len() + drawn.len());
    // The blank left between two tags inside one quoted value colours nothing.
    let blank = |range: TextRange| {
        text.get(usize::from(range.start())..usize::from(range.end()))
            .is_some_and(|piece| piece.trim().is_empty())
    };
    for token in painted.drain(..) {
        let mut at = token.range.start();
        let from = drawn.partition_point(|tag| tag.range.end() <= token.range.start());
        for tag in drawn[from..]
            .iter()
            .take_while(|tag| tag.range.start() < token.range.end())
        {
            if tag.range.start() > at && !blank(TextRange::new(at, tag.range.start())) {
                kept.push(SemanticToken {
                    range: TextRange::new(at, tag.range.start()),
                    ..token
                });
            }
            at = at.max(tag.range.end());
        }
        if at < token.range.end() && !blank(TextRange::new(at, token.range.end())) {
            kept.push(SemanticToken {
                range: TextRange::new(at, token.range.end()),
                ..token
            });
        }
    }
    kept.extend(drawn);
    kept.sort_by_key(|token| (token.range.start(), token.range.end()));
    *painted = kept;
}

/// One range per line `range` covers, without the line breaks: the protocol cannot encode a token
/// that crosses one.
fn lines_of(text: &str, range: TextRange) -> Vec<TextRange> {
    let Some(slice) = text.get(usize::from(range.start())..usize::from(range.end())) else {
        return Vec::new();
    };
    let mut ranges = Vec::new();
    let mut at = range.start();
    for piece in slice.split_inclusive('\n') {
        let length = TextSize::try_from(piece.len()).unwrap_or_default();
        let visible =
            TextSize::try_from(piece.trim_end_matches(['\n', '\r']).len()).unwrap_or_default();
        if visible > TextSize::from(0) {
            ranges.push(TextRange::at(at, visible));
        }
        at += length;
    }
    ranges
}

/// Turns the constant read off an enum into the case it is.
///
/// By adjacency, and that is exact rather than a guess: `Foo::BAR` is the only way to write one,
/// so the constant's token is the next one after the receiver's with nothing but `::` between
/// them. Matching on the receiver's *resolution* instead would mean resolving every constant
/// access in the file, which is the most expensive question a request can ask.
fn settle_cases(painted: &mut [SemanticToken], enums: &[phrost_model::TextRange]) {
    for index in 0..painted.len() {
        let token = painted[index];
        // The three modifiers a class-constant access is emitted with, and nothing else is.
        let is_constant_access = token.kind == TokenKind::Property
            && token.modifiers.is_static
            && token.modifiers.is_readonly
            && !token.modifiers.is_declaration;
        if !is_constant_access {
            continue;
        }
        let follows_an_enum = index > 0
            && enums.contains(&painted[index - 1].range)
            && painted[index - 1].range.end() + phrost_model::TextSize::new(2)
                == token.range.start();
        if follows_an_enum {
            painted[index].kind = TokenKind::EnumMember;
        }
    }
}
