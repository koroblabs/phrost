//! What an interface taken out of a class would say, and whether one may be taken out at all.
//!
//! Every refusal is one where the files that would result do not load, or mean something other than
//! the class did.

use std::path::PathBuf;

use phrost_hir::{ClassData, ClassKind, FileHir, ImportKind, MemberData, MemberKind};
use phrost_model::{Name, TextRange, TextSize, Visibility};

use crate::view::IndexView;

/// An interface to write beside a class, and the edit that makes the class implement it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ExtractedInterface {
    /// The interface's short name.
    pub name: String,
    pub class: String,
    pub path: PathBuf,
    pub namespace: Option<String>,
    pub strict_types: bool,
    /// Whole `use` statements, in the order the class file writes them.
    pub imports: Vec<String>,
    /// Docblock and signature of each method, in declaration order.
    pub methods: Vec<ExtractedMethod>,
    /// Where the class takes the interface, and what it writes there.
    pub implements_at: TextSize,
    pub implements: String,
}

/// One method as the class wrote it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ExtractedMethod {
    /// The whitespace the declaration's first line opens with.
    pub indent: String,
    pub docblock: Option<String>,
    /// Modifiers from the first keyword to the end of the return type, without `;`.
    pub signature: String,
}

/// The named class the request is on, with what the def-map calls it.
pub(crate) struct NamedClass<'h> {
    pub(crate) hir: &'h FileHir,
    pub(crate) data: &'h ClassData,
    pub(crate) fqn: Name,
}

impl<'h> NamedClass<'h> {
    /// The class's public methods a caller of an instance can name: no constructor, nothing magic,
    /// and nothing only an `@method` tag claims.
    pub(crate) fn public_methods(&self) -> impl Iterator<Item = &'h MemberData> + use<'h> {
        let hir = self.hir;
        hir.member_list(self.data.members)
            .iter()
            .map(move |&id| hir.member(id))
            .filter(|member| {
                member.kind == MemberKind::Method
                    && member.visibility == Visibility::Public
                    && !member.from_docblock
                    && !member.name.as_str().starts_with("__")
            })
    }

    pub(crate) fn short(&self) -> &str {
        phrost_model::short_name(self.fqn.as_str())
    }

    pub(crate) fn namespace(&self) -> Option<&str> {
        self.fqn
            .as_str()
            .rsplit_once('\\')
            .map(|(before, _)| before)
    }
}

impl<'a> IndexView<'a> {
    /// The class whose name `at` touches. Never an anonymous one.
    pub(crate) fn declared_class_at(&self, at: TextRange) -> Option<NamedClass<'_>> {
        let open = self.current()?;
        let hir = open.hir();
        let (id, data) = hir.classes().find(|(_, class)| {
            !class.is_anonymous
                && class.name_range.start() <= at.end()
                && at.start() <= class.name_range.end()
        })?;
        let symbol = open
            .scope()
            .symbol_of(phrost_defmap::DeclarationSource::Class(id))?;
        Some(NamedClass {
            hir,
            data,
            fqn: symbol.fqn.clone(),
        })
    }

    /// The current file's path, absolute.
    pub(crate) fn current_absolute_path(&self) -> Option<PathBuf> {
        let path = PathBuf::from(self.file_path(self.current_file()?)?);
        match path.is_absolute() {
            true => Some(path),
            false => Some(self.skeleton.root()?.join(path)),
        }
    }

    /// The interface the class named at `at` could be given.
    pub fn extracted_interface(&self, at: TextRange) -> Option<ExtractedInterface> {
        let class = self.declared_class_at(at)?;
        if class.data.kind != ClassKind::Class || class.hir.namespaces().len() > 1 {
            return None;
        }
        class.public_methods().next()?;

        // A class the autoloader cannot find from its path gives no place to put a sibling it can.
        let path = self.current_absolute_path()?;
        let namespace = class.namespace().unwrap_or_default();
        if path.file_stem()?.to_str()? != class.short()
            || !self
                .skeleton
                .permitted_namespaces(&path)
                .iter()
                .any(|one| one == namespace)
        {
            return None;
        }

        let name = format!("{}Interface", class.short());
        let fqn = match class.namespace() {
            Some(namespace) => format!("{namespace}\\{name}"),
            None => name.clone(),
        };
        let target = path.with_file_name(format!("{name}.php"));
        if self.class_location(&fqn).is_some()
            || self.skeleton.holds_path(&target)
            || self.binds_by_import(class.data.name_range.start(), &name, ImportKind::ClassLike)
        {
            return None;
        }

        let text = self.current_text()?;
        let mut copied = Copied::default();
        let mut methods = Vec::new();
        for member in class.public_methods() {
            methods.push(copied.method(self, &class, text, member)?);
        }

        let (implements_at, implements) = Self::implements_clause(&class, &name);
        Some(ExtractedInterface {
            imports: copied.imports(self, class.hir),
            class: class.short().to_owned(),
            namespace: class.namespace().map(str::to_owned),
            strict_types: class.hir.strict_types(),
            path: target,
            name,
            methods,
            implements_at,
            implements,
        })
    }

    fn implements_clause(class: &NamedClass<'_>, name: &str) -> (TextSize, String) {
        let end_of = |list| {
            class
                .hir
                .name_ref_list(list)
                .iter()
                .map(|&id| class.hir.name_ref(id).range.end())
                .max()
        };
        match end_of(class.data.implements) {
            Some(end) => (end, format!(", {name}")),
            None => (
                end_of(class.data.extends).unwrap_or(class.data.name_range.end()),
                format!(" implements {name}"),
            ),
        }
    }
}

/// What the copied text reaches for, gathered while it is copied.
#[derive(Default)]
struct Copied {
    ranges: Vec<TextRange>,
    /// Words written in a docblock's types: lowering records no name for a prefixed tag such as
    /// `@phpstan-return`.
    docblock_words: Vec<String>,
}

impl Copied {
    /// `None` when the signature says something an interface cannot: `parent`.
    fn method(
        &mut self,
        view: &IndexView<'_>,
        class: &NamedClass<'_>,
        text: &str,
        member: &MemberData,
    ) -> Option<ExtractedMethod> {
        let name_start = usize::from(member.name_range.start());
        let start = keywords_start(&text[..name_start])?;
        let end = signature_end(text, usize::from(member.name_range.end()));
        self.ranges.push(TextRange::new(
            TextSize::try_from(start).ok()?,
            TextSize::try_from(end).ok()?,
        ));

        let written = &text[start..end];
        let function = written.to_ascii_lowercase().find("function")?;
        let mut signature = String::new();
        for word in written[..function].split_whitespace() {
            if !word.eq_ignore_ascii_case("final") && !word.eq_ignore_ascii_case("abstract") {
                signature.push_str(word);
                signature.push(' ');
            }
        }
        signature.push_str(&rewritten(
            &written[function..],
            &code_words(&written[function..]),
            class.short(),
        )?);

        let docblock = match member.docblock {
            Some(id) => {
                let data = class.hir.docblock(id);
                self.ranges.push(data.range);
                let words = type_words(&data.text);
                self.docblock_words.extend(
                    words
                        .iter()
                        .map(|word| data.text[word.0..word.1].to_owned()),
                );
                Some(rewritten(&data.text, &words, class.short())?)
            }
            None => None,
        };

        Some(ExtractedMethod {
            indent: view.indentation_at(TextSize::try_from(start).ok()?),
            docblock,
            signature,
        })
    }

    /// The `use` statements the copied text is read through.
    fn imports(&self, view: &IndexView<'_>, hir: &FileHir) -> Vec<String> {
        let Some(open) = view.current() else {
            return Vec::new();
        };
        let scope = open.scope();
        let mut used = rustc_hash::FxHashSet::default();
        for (_, reference) in hir.name_refs() {
            if !self
                .ranges
                .iter()
                .any(|range| range.contains_range(reference.range))
            {
                continue;
            }
            let binding = scope.scope_at(reference.range.start()).import_of(
                reference.path.as_str(),
                reference.anchor,
                reference.kind,
            );
            used.extend(binding.map(|binding| binding.import()));
        }
        hir.imports()
            .filter(|(id, import)| {
                used.contains(id)
                    || import.kind == ImportKind::ClassLike
                        && self
                            .docblock_words
                            .iter()
                            .any(|word| word.eq_ignore_ascii_case(import.local.as_str()))
            })
            .map(|(_, import)| {
                let table = match import.kind {
                    ImportKind::ClassLike => "",
                    ImportKind::Function => "function ",
                    ImportKind::Constant => "const ",
                };
                match &import.alias {
                    Some(alias) => format!("use {table}{} as {alias};", import.path),
                    None => format!("use {table}{};", import.path),
                }
            })
            .collect()
    }
}

/// Where the declaration's keywords begin, given the text up to the method's name. Attributes stay
/// behind: `#[\Override]` on an interface method is a compile error.
fn keywords_start(before: &str) -> Option<usize> {
    let mut rest = before.trim_end_matches(|ch: char| ch.is_whitespace() || ch == '&');
    let mut start = None;
    loop {
        let word = rest
            .rfind(|ch: char| !ch.is_ascii_alphabetic())
            .map_or(0, |at| at + 1);
        let keyword = rest[word..].to_ascii_lowercase();
        if !matches!(
            keyword.as_str(),
            "function" | "public" | "static" | "final" | "abstract"
        ) {
            return start;
        }
        start = Some(word);
        rest = rest[..word].trim_end();
    }
}

/// How far a string or comment opening at `at` runs, and whether it is a comment.
fn skipped(bytes: &[u8], at: usize) -> Option<(usize, bool)> {
    let next = bytes.get(at + 1).copied();
    match bytes[at] {
        quote @ (b'\'' | b'"') => {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != quote {
                end += 1 + usize::from(bytes[end] == b'\\');
            }
            Some(((end + 1).min(bytes.len()), false))
        }
        b'/' if next == Some(b'*') => {
            let end = bytes[at + 2..]
                .windows(2)
                .position(|pair| pair == b"*/")
                .map_or(bytes.len(), |found| at + 2 + found + 2);
            Some((end, true))
        }
        b'/' if next == Some(b'/') => Some((line_end(bytes, at), true)),
        b'#' if next != Some(b'[') => Some((line_end(bytes, at), true)),
        _ => None,
    }
}

fn line_end(bytes: &[u8], at: usize) -> usize {
    bytes[at..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(bytes.len(), |found| at + found)
}

/// Where the signature's last token ends: before the `{` or `;` that follows it, and before any
/// comment in between, which would swallow the `;` written after it.
fn signature_end(text: &str, from: usize) -> usize {
    let bytes = text.as_bytes();
    let (mut at, mut end, mut depth) = (from, from, 0_u32);
    while at < bytes.len() {
        if let Some((after, comment)) = skipped(bytes, at) {
            if !comment {
                end = after;
            }
            at = after;
            continue;
        }
        match bytes[at] {
            b'{' | b';' if depth == 0 => break,
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        at += 1;
        if !bytes[at - 1].is_ascii_whitespace() {
            end = at;
        }
    }
    end
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// The words of code that are not a variable, a member, or part of a qualified name.
fn code_words(code: &str) -> Vec<(usize, usize)> {
    let bytes = code.as_bytes();
    let mut words = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if let Some((after, _)) = skipped(bytes, at) {
            at = after;
        } else if is_word(bytes[at]) {
            let start = at;
            while at < bytes.len() && is_word(bytes[at]) {
                at += 1;
            }
            let before = code[..start].trim_end();
            if !(before.ends_with(['$', '\\']) || before.ends_with("->") || before.ends_with("::"))
            {
                words.push((start, at));
            }
        } else {
            at += 1;
        }
    }
    words
}

/// The words standing in the type position of a docblock's tags, never in its prose.
fn type_words(docblock: &str) -> Vec<(usize, usize)> {
    let mut words = Vec::new();
    for (tag_at, _) in docblock.match_indices('@') {
        let tag = &docblock[tag_at + 1..];
        let tag = tag
            .strip_prefix("phpstan-")
            .or_else(|| tag.strip_prefix("psalm-"))
            .unwrap_or(tag);
        let name_len = tag
            .find(|ch: char| !(ch.is_ascii_alphabetic() || ch == '-'))
            .unwrap_or(tag.len());
        if !matches!(
            &tag[..name_len],
            "param"
                | "return"
                | "throws"
                | "var"
                | "param-out"
                | "assert"
                | "assert-if-true"
                | "assert-if-false"
        ) {
            continue;
        }
        let after = &tag[name_len..];
        let types = after.trim_start_matches([' ', '\t']);
        let from = docblock.len() - types.len();
        let to = from + type_length(types);
        words.extend(
            code_words(&docblock[from..to])
                .into_iter()
                .map(|(start, end)| (from + start, from + end)),
        );
    }
    words
}

/// How much of `text` is one type expression.
fn type_length(text: &str) -> usize {
    let mut depth = 0_u32;
    for (at, ch) in text.char_indices() {
        match ch {
            '<' | '(' | '{' | '[' => depth += 1,
            '>' | ')' | '}' | ']' => depth = depth.saturating_sub(1),
            _ if ch.is_whitespace() && depth == 0 => {
                let goes_on = text[..at].ends_with([':', '|', '&'])
                    || text[at..].trim_start().starts_with(['|', '&']);
                if !goes_on || ch == '\n' {
                    return at;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// `text` with every `self` among `words` naming the class, which is what it meant where it was
/// written and would not mean in an interface. `None` for `parent`, which an interface has none of.
fn rewritten(text: &str, words: &[(usize, usize)], class: &str) -> Option<String> {
    let mut out = String::new();
    let mut copied = 0;
    for &(start, end) in words {
        match &text[start..end] {
            word if word.eq_ignore_ascii_case("parent") => return None,
            word if word.eq_ignore_ascii_case("self") => {
                out.push_str(&text[copied..start]);
                out.push_str(class);
                copied = end;
            }
            _ => {}
        }
    }
    out.push_str(&text[copied..]);
    Some(out)
}
