//! Whether a by-reference parameter is replaced, or only written into.
//!
//! A `&` on a parameter says the callee can reach the caller's variable, and two very different
//! functions are written with it. One puts a new value there -- `preg_match`'s `$matches`, a
//! `setValueAtPath(?array &$data)` that may leave `null` behind. The other only writes *into* what
//! it was handed: Guzzle's `Middleware::history(&$container)` appends to it, and takes the `&` so
//! that an array works as well as an `ArrayAccess` object -- an append to an array passed by value
//! would never reach the caller. Read as the first kind, `history($this->sent)` on a
//! `private \ArrayObject $sent` was "may write `array|ArrayAccess` into it", where the callee never
//! writes anything into the property at all.
//!
//! Only the body can tell them apart, and closed files keep no body -- so the fact is settled here,
//! once, and travels with the parameter.
//!
//! # A text scan, and the direction of its errors
//!
//! Read off the body's text rather than by walking the tree, for the reason `own_arguments.rs`
//! gives: the answer only ever **withholds** a finding. Every use of the name that is not plainly a
//! write into it -- an assignment, an operator-assignment, an increment, a `foreach` target, a
//! `=> $name`, a reference taken outside a `use` list -- counts as a replacement, and so does
//! every use the scan cannot classify. A comment saying `$data = null` therefore costs nothing but
//! the silence this buys.
//!
//! What it gives up: a name passed on to another call, which may itself take it by reference and
//! replace it, reads as written into. `is_array($container)` is in exactly the functions this is
//! for, and refusing every call would refuse them all; the cost is a finding missed through a
//! chain of two `&` parameters.

use lspkit_arena::IdSlice;
use mago_span::HasSpan;
use phrost_hir::ParamId;

use crate::lowerer::Lowerer;

impl<'p> Lowerer<'_, 'p> {
    /// Marks each by-reference parameter of `params` that `body` only writes into.
    pub(crate) fn settle_reference_writes(
        &mut self,
        params: IdSlice<ParamId>,
        body: &impl HasSpan,
    ) {
        let ids = self.builder.param_ids(params);
        if !ids.iter().any(|&id| self.builder.param(id).by_reference) {
            return;
        }
        let source = self.parsed_source();
        let span = body.span();
        let (start, end) = (span.start.offset as usize, span.end.offset as usize);
        // Clamped as `reads_own_arguments` clamps it: a repaired parse can carry a span past the
        // text it was re-parsed from.
        let Some(text) = source.get(start.min(source.len())..end.min(source.len())) else {
            return;
        };
        let settled: Vec<ParamId> = ids
            .into_iter()
            .filter(|&id| {
                let param = self.builder.param(id);
                // `@param-out` says outright that something is written back, which outranks a
                // reading of the body.
                param.by_reference
                    && param.out_type_ref.is_none()
                    && only_written_into(text, param.name.as_str())
            })
            .collect();
        for id in settled {
            self.builder.param_mut(id).writes_only_into = true;
        }
    }
}

/// Whether every use of `$name` in `text` reads it or writes into it -- and there is one.
///
/// A body that never names the parameter says nothing about it: the stub set declares every
/// function with an empty `{}`, and an empty body read as "never replaced" would answer for the
/// engine.
fn only_written_into(text: &str, name: &str) -> bool {
    let variable = format!("${name}");
    let bytes = text.as_bytes();
    let mut from = 0;
    let mut named = false;
    while let Some(found) = text[from..].find(&variable) {
        let at = from + found;
        let after = at + variable.len();
        from = after;
        // `$containers` is another name.
        if bytes
            .get(after)
            .is_some_and(|&next| next == b'_' || next.is_ascii_alphanumeric() || next >= 0x80)
        {
            continue;
        }
        if replaces(&text[..at], &text[after..]) {
            return false;
        }
        named = true;
    }
    named
}

/// Whether the use between `before` and `after` puts a new value in the variable's place.
fn replaces(before: &str, after: &str) -> bool {
    let before = before.trim_end();
    let after = after.trim_start();
    // `++$x`, `--$x`, `foreach (... as $x)`, `as $k => $x`, and `= &$x` -- an alias through which
    // anything can be written.
    if before.ends_with("++")
        || before.ends_with("--")
        || before.ends_with("=>")
        || ends_with_word(before, "as")
    {
        return true;
    }
    if let Some(head) = before.strip_suffix('&') {
        // `use (&$x)` and `use ($a, &$x)` capture it: the closure's writes are this body's, and
        // they are scanned with it. Anything else takes a reference somebody else can write.
        let head = head.trim_end();
        if !(head.ends_with('(') || head.ends_with(',')) {
            return true;
        }
    }
    if after.starts_with("++") || after.starts_with("--") {
        return true;
    }
    // An element or a member: `$x[] = ...`, `$x['k'] = ...`, `$x->items[] = ...`.
    if after.starts_with('[') || after.starts_with("->") || after.starts_with("?->") {
        return false;
    }
    // `=`, but not `==`, `===` or `=>`.
    if let Some(rest) = after.strip_prefix('=') {
        return !(rest.starts_with('=') || rest.starts_with('>'));
    }
    const COMPOUND: [&str; 13] = [
        ".=", "+=", "-=", "*=", "/=", "%=", "**=", "??=", "|=", "&=", "^=", "<<=", ">>=",
    ];
    COMPOUND.iter().any(|operator| after.starts_with(operator))
}

/// Whether `text` ends with `word` standing alone.
fn ends_with_word(text: &str, word: &str) -> bool {
    text.len() >= word.len()
        && text[text.len() - word.len()..].eq_ignore_ascii_case(word)
        && !text[..text.len() - word.len()]
            .bytes()
            .next_back()
            .is_some_and(|byte| byte == b'_' || byte.is_ascii_alphanumeric())
}
