//! Which groups a PCRE pattern captures, and which of them every match is sure to fill.
//!
//! What `preg_match($pattern, $subject, $matches)` leaves in `$matches` is decided by the pattern,
//! and only by the pattern: `[0]` and one key per capturing group, named groups twice, and the
//! groups after the last one that took part in the match left out entirely. A group in the middle
//! that took no part is `''`, so a key is missing only when every group from it onwards may sit a
//! match out -- which is why the answer is a list of groups with one bit each rather than a count.
//!
//! Read from the pattern's text alone, which is the whole statement of what the call can write.
//! Anything this does not follow -- a branch reset, a conditional group, a duplicate name -- is
//! `None`, and the call keeps the plain `array<string>` its declaration states. A reader that
//! guessed would be inventing keys a real match does not have.

/// One capturing group, in the order PCRE numbers them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Group {
    /// `(?<year>...)`, `(?P<year>...)` or `(?'year'...)`.
    pub(crate) name: Option<String>,
    /// Whether every match fills it: not under a quantifier that allows zero, not in one branch of
    /// an alternation, not inside a negative lookaround.
    pub(crate) certain: bool,
}

/// The capturing groups of a whole PHP pattern, delimiters and modifiers included.
pub(crate) fn capture_groups(pattern: &str) -> Option<Vec<Group>> {
    let (body, modifiers) = split_delimiters(pattern)?;
    let mut reader = Reader {
        text: body.as_bytes(),
        at: 0,
        extended: modifiers.contains('x'),
        auto_capture: !modifiers.contains('n'),
        groups: Vec::new(),
    };
    reader.sequence(0)?;
    if reader.at != reader.text.len() || reader.groups.len() > MOST_GROUPS {
        return None;
    }
    let mut seen: Vec<&str> = Vec::new();
    for group in &reader.groups {
        if let Some(name) = group.name.as_deref() {
            if seen.contains(&name) {
                return None;
            }
            seen.push(name);
        }
    }
    Some(reader.groups)
}

/// The pattern between its delimiters, and the modifiers after the closing one.
///
/// PHP's own rule: leading whitespace is skipped, the delimiter is any character that is not
/// alphanumeric, a backslash or NUL, and a bracket closes with its partner -- counting nested
/// pairs, as `php_pcre.c` does.
fn split_delimiters(pattern: &str) -> Option<(&str, &str)> {
    let pattern = pattern.trim_start();
    let open = pattern.chars().next()?;
    if open.is_alphanumeric() || open == '\\' || open == '\0' || !open.is_ascii() {
        return None;
    }
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        other => other,
    };
    let bytes = pattern.as_bytes();
    let (open, close) = (open as u8, close as u8);
    let mut depth = 0usize;
    let mut at = 1;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b'\\' {
            at += 2;
            continue;
        }
        if byte == close && open != close {
            if depth == 0 {
                return Some((&pattern[1..at], &pattern[at + 1..]));
            }
            depth -= 1;
        } else if byte == close {
            return Some((&pattern[1..at], &pattern[at + 1..]));
        } else if byte == open {
            depth += 1;
        }
        at += 1;
    }
    None
}

struct Reader<'t> {
    text: &'t [u8],
    at: usize,
    extended: bool,
    auto_capture: bool,
    groups: Vec<Group>,
}

/// How a group's contents relate to the match it is part of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    /// Captures.
    Capturing,
    /// Groups without capturing, or a positive lookaround, which fills what it holds when it holds.
    Plain,
    /// A negative lookaround: whatever it holds never makes it into a match.
    Never,
}

/// The most groups a pattern may have before this stops counting. Far past anything written by
/// hand; a generated pattern beyond it keeps the declaration's answer.
const MOST_GROUPS: usize = 99;

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn starts_with(&self, prefix: &[u8]) -> bool {
        self.text[self.at..].starts_with(prefix)
    }

    /// Alternatives up to the `)` closing the group at `depth`, or the end of the pattern.
    ///
    /// Returns the first group index this sequence opened, so its caller can mark every group it
    /// holds; the indices are contiguous because PCRE numbers groups by their opening parenthesis.
    fn sequence(&mut self, depth: usize) -> Option<usize> {
        let first = self.groups.len();
        let mut alternated = false;
        loop {
            self.skip_extended();
            match self.peek() {
                None if depth == 0 => break,
                None => return None,
                Some(b')') if depth > 0 => break,
                Some(b')') => return None,
                Some(b'|') => {
                    self.at += 1;
                    alternated = true;
                }
                Some(b'(') => self.group(depth)?,
                Some(b'[') => self.class()?,
                Some(b'\\') => self.escape()?,
                Some(_) => self.at += 1,
            }
        }
        if alternated {
            self.uncertain_from(first);
        }
        Some(first)
    }

    /// A parenthesised group, from its `(` to past its quantifier.
    fn group(&mut self, depth: usize) -> Option<()> {
        self.at += 1;
        // Before the opening is read, so a capturing group counts itself among what it holds.
        let first = self.groups.len();
        let opened = match self.opening()? {
            Some(opened) => opened,
            // A closed construct with nothing inside to count: `(?i)`, `(?#...)`, `(?R)`, `(*UTF8)`.
            None => return Some(()),
        };
        self.sequence(depth + 1)?;
        if self.peek() != Some(b')') {
            return None;
        }
        self.at += 1;
        let optional = self.quantifier_allows_zero();
        if optional || opened == Opened::Never {
            self.uncertain_from(first);
        }
        Some(())
    }

    /// What the text after a `(` opens, having consumed it. `None` for a construct that closes
    /// itself and holds nothing.
    fn opening(&mut self) -> Option<Option<Opened>> {
        if self.peek() == Some(b'*') {
            // A verb or a start-of-pattern option: `(*UTF8)`, `(*SKIP)`.
            self.skip_past(b')')?;
            return Some(None);
        }
        if self.peek() != Some(b'?') {
            return Some(Some(self.capturing(None)));
        }
        self.at += 1;
        let opened = match self.peek()? {
            b':' | b'>' | b'=' => {
                self.at += 1;
                Opened::Plain
            }
            b'!' => {
                self.at += 1;
                Opened::Never
            }
            b'#' => {
                self.skip_past(b')')?;
                return Some(None);
            }
            // A branch reset and a conditional group number their contents in ways this does not
            // follow.
            b'|' | b'(' => return None,
            b'<' if matches!(self.text.get(self.at + 1), Some(b'=')) => {
                self.at += 2;
                Opened::Plain
            }
            b'<' if matches!(self.text.get(self.at + 1), Some(b'!')) => {
                self.at += 2;
                Opened::Never
            }
            b'<' => {
                self.at += 1;
                let name = self.name_until(b'>')?;
                self.capturing(Some(name))
            }
            b'\'' => {
                self.at += 1;
                let name = self.name_until(b'\'')?;
                self.capturing(Some(name))
            }
            b'P' if self.starts_with(b"P<") => {
                self.at += 2;
                let name = self.name_until(b'>')?;
                self.capturing(Some(name))
            }
            // `(?P=name)` and `(?P>name)`: a back reference and a subroutine call.
            b'P' => {
                self.skip_past(b')')?;
                return Some(None);
            }
            // Recursion and subroutine calls: `(?R)`, `(?1)`, `(?-1)`, `(?&name)`.
            b'R' | b'&' | b'+' | b'-' | b'0'..=b'9' if self.is_call() => {
                self.skip_past(b')')?;
                return Some(None);
            }
            // Inline options: `(?i)` sets them for the rest of the group, `(?i:...)` opens one.
            _ => {
                while let Some(byte) = self.peek() {
                    match byte {
                        b')' => {
                            self.at += 1;
                            return Some(None);
                        }
                        b':' => {
                            self.at += 1;
                            return Some(Some(Opened::Plain));
                        }
                        b'a'..=b'z' | b'A'..=b'Z' | b'-' | b'^' => self.at += 1,
                        _ => return None,
                    }
                }
                return None;
            }
        };
        Some(Some(opened))
    }

    /// Whether the text after `(?` is a recursion or subroutine call rather than inline options --
    /// `(?-i)` turns an option off and `(?-1)` calls the previous group.
    fn is_call(&self) -> bool {
        match self.peek() {
            Some(b'R' | b'&') => true,
            Some(b'0'..=b'9') => true,
            Some(b'+' | b'-') => matches!(self.text.get(self.at + 1), Some(b'0'..=b'9')),
            _ => false,
        }
    }

    fn capturing(&mut self, name: Option<String>) -> Opened {
        if name.is_none() && !self.auto_capture {
            return Opened::Plain;
        }
        self.groups.push(Group {
            name,
            certain: true,
        });
        Opened::Capturing
    }

    fn name_until(&mut self, end: u8) -> Option<String> {
        let start = self.at;
        while let Some(byte) = self.peek() {
            if byte == end {
                let name = std::str::from_utf8(&self.text[start..self.at]).ok()?;
                self.at += 1;
                let valid = !name.is_empty()
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    && !name.as_bytes()[0].is_ascii_digit();
                return valid.then(|| name.to_owned());
            }
            self.at += 1;
        }
        None
    }

    fn skip_past(&mut self, end: u8) -> Option<()> {
        while let Some(byte) = self.peek() {
            self.at += 1;
            if byte == end {
                return Some(());
            }
        }
        None
    }

    /// A `[...]` class, which holds no groups and in which `(` and `|` are characters.
    fn class(&mut self) -> Option<()> {
        self.at += 1;
        if self.peek() == Some(b'^') {
            self.at += 1;
        }
        // A `]` first is a character, not the end.
        if self.peek() == Some(b']') {
            self.at += 1;
        }
        while let Some(byte) = self.peek() {
            match byte {
                b'\\' => self.at += 2,
                b'[' if matches!(self.text.get(self.at + 1), Some(b':' | b'.' | b'=')) => {
                    let kind = self.text[self.at + 1];
                    self.at += 2;
                    while self.peek().is_some() && !(self.starts_with(&[kind, b']'])) {
                        self.at += 1;
                    }
                    self.at += 2;
                }
                b']' => {
                    self.at += 1;
                    return Some(());
                }
                _ => self.at += 1,
            }
        }
        None
    }

    /// A backslash and what it escapes, including the braced and quoted forms whose contents
    /// would otherwise read as a quantifier or a group.
    fn escape(&mut self) -> Option<()> {
        self.at += 1;
        let escaped = self.peek()?;
        self.at += 1;
        match escaped {
            // `\Q...\E` quotes everything up to the `\E`, or the end of the pattern.
            b'Q' => {
                while self.peek().is_some() && !self.starts_with(b"\\E") {
                    self.at += 1;
                }
                if self.peek().is_some() {
                    self.at += 2;
                }
            }
            b'x' | b'o' | b'p' | b'P' | b'g' | b'k' | b'N' | b'u' if self.peek() == Some(b'{') => {
                self.skip_past(b'}')?;
            }
            b'g' | b'k' if self.peek() == Some(b'<') => self.skip_past(b'>')?,
            b'g' | b'k' if self.peek() == Some(b'\'') => {
                self.at += 1;
                self.skip_past(b'\'')?;
            }
            _ => {}
        }
        Some(())
    }

    /// In `x` mode, whitespace and `#` comments between tokens.
    fn skip_extended(&mut self) {
        if !self.extended {
            return;
        }
        while let Some(byte) = self.peek() {
            match byte {
                b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c' => self.at += 1,
                b'#' => {
                    while let Some(byte) = self.peek() {
                        self.at += 1;
                        if byte == b'\n' {
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
    }

    /// Consumes a quantifier after a group, answering whether it lets the group match zero times.
    fn quantifier_allows_zero(&mut self) -> bool {
        self.skip_extended();
        let allows_zero = match self.peek() {
            Some(b'?' | b'*') => {
                self.at += 1;
                true
            }
            Some(b'+') => {
                self.at += 1;
                false
            }
            Some(b'{') => match self.counted() {
                Some(minimum) => minimum == 0,
                None => return false,
            },
            _ => return false,
        };
        // Lazy or possessive: `??`, `*+`, `{2,}?`.
        if matches!(self.peek(), Some(b'?' | b'+')) {
            self.at += 1;
        }
        allows_zero
    }

    /// A `{n}`, `{n,}`, `{n,m}` or `{,m}` quantifier, answering its minimum. Anything else after a
    /// `{` is a literal brace and is left for the sequence to read as a character.
    fn counted(&mut self) -> Option<u32> {
        let rest = &self.text[self.at + 1..];
        let end = rest.iter().position(|&b| b == b'}')?;
        let inside = std::str::from_utf8(&rest[..end]).ok()?;
        let (low, high) = match inside.split_once(',') {
            Some((low, high)) => (low.trim(), Some(high.trim())),
            None => (inside.trim(), None),
        };
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let minimum = match (low, high) {
            ("", Some(high)) if digits(high) => 0,
            (low, None) if digits(low) => low.parse().ok()?,
            (low, Some(high)) if digits(low) && (high.is_empty() || digits(high)) => {
                low.parse().ok()?
            }
            _ => return None,
        };
        self.at += end + 2;
        Some(minimum)
    }

    fn uncertain_from(&mut self, first: usize) {
        for group in &mut self.groups[first..] {
            group.certain = false;
        }
    }
}

#[cfg(test)]
mod tests;
