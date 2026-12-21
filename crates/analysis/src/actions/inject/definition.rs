//! The service definition that hands a class its constructor's arguments, with one more.
//!
//! YAML read a line at a time, as every reader of a container's configuration here does: what is
//! needed is one definition's keys and the list under one of them. Written in the two forms a list
//! has -- `['@a', '@b']`, on the key's own line or below it and over as many as it takes, and a
//! `- '@a'` per line -- and refused for any other, and for a list whose length is not the constructor's: a definition that has already
//! come apart from its class is not one to append to.

use std::{path::Path, sync::Arc};

use phrost_model::{Name, TextRange, TextSize};
use phrost_view::{DefinitionFileRule, services::Service};

use super::super::{FileEdits, OtherFile, SubjectSites, TextEdit};

/// The edits that hand `service` to every definition of `class`, after the `takes` arguments each
/// one already lists.
///
/// Empty where the container works the arguments out for itself. `None` when a definition cannot
/// be extended, or none of the places naming the class is one.
pub(super) fn handing(
    sites: &SubjectSites<'_, '_>,
    class: &Name,
    named: &[(Arc<Path>, TextRange)],
    rule: &DefinitionFileRule,
    takes: usize,
    service: &Service,
) -> Option<Vec<FileEdits>> {
    let read = sites.other_files()?.0;
    let mut out: Vec<FileEdits> = Vec::new();
    let mut defined = false;
    for (path, range) in named {
        let file = OtherFile::Configuration(Arc::clone(path));
        let text = read(&file)?;
        // The index may be a moment behind the buffer.
        if !text
            .get(usize::from(range.start())..usize::from(range.end()))?
            .trim_start_matches('\\')
            .eq_ignore_ascii_case(class.as_str())
        {
            return None;
        }
        let Some(definition) = Definition::at(&text, usize::from(range.start()), rule) else {
            continue;
        };
        defined = true;
        let Some(edit) = definition.handed(takes, &service.id, rule)? else {
            continue;
        };
        match out.iter_mut().find(|edits| edits.file == file) {
            Some(edits) => edits.edits.push(edit),
            None => out.push(FileEdits {
                file,
                edits: vec![edit],
            }),
        }
    }
    defined.then_some(out)
}

/// One line of the file: where it starts, how far in it is, and what it says.
#[derive(Clone, Copy)]
struct Line<'t> {
    start: usize,
    indent: usize,
    content: &'t str,
}

impl<'t> Line<'t> {
    fn all(text: &'t str) -> Vec<Self> {
        let mut start = 0;
        text.split_inclusive('\n')
            .map(|line| {
                let written = line.trim_end();
                let content = written.trim_start();
                let one = Self {
                    start,
                    indent: written.len() - content.len(),
                    content,
                };
                start += line.len();
                one
            })
            .collect()
    }

    fn end(&self) -> usize {
        self.start + self.indent + self.content.len()
    }

    /// A blank line and a comment say nothing about the structure around them.
    fn says_nothing(&self) -> bool {
        self.content.is_empty() || self.content.starts_with('#')
    }

    /// What stands after `key:`, when that is what the line is.
    fn value_of(&self, key: &str) -> Option<&'t str> {
        let rest = self.content.strip_prefix(key)?.strip_prefix(':')?;
        (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim())
    }
}

/// A list of arguments as it is written, and how the next one joins it.
struct Listed<'t> {
    items: Vec<&'t str>,
    /// Where the next one goes, and what stands before and behind it there.
    after: usize,
    before: String,
    behind: &'static str,
}

/// One service's definition.
struct Definition<'t> {
    text: &'t str,
    lines: Vec<Line<'t>>,
    /// The line of its id.
    id: usize,
    /// The lines of its body, and what its own keys are indented by.
    body: std::ops::Range<usize>,
    depth: usize,
}

impl<'t> Definition<'t> {
    /// The definition whose class or id is written at `offset`. `None` for a place that only
    /// refers to the class: an argument, an alias.
    fn at(text: &'t str, offset: usize, rule: &DefinitionFileRule) -> Option<Self> {
        let lines = Line::all(text);
        let line = lines.iter().rposition(|line| line.start <= offset)?;
        let named = lines[line];
        let under_class = named.value_of(&rule.class).is_some();
        let before = text.get(named.start..offset)?.trim();
        let id = match under_class {
            true => (0..line)
                .rev()
                .find(|&at| !lines[at].says_nothing() && lines[at].indent < named.indent)?,
            // The id itself, with nothing after it: anything there is an alias or a flow mapping.
            false => {
                let opens = matches!(before, "" | "'" | "\"" | "\\");
                if !opens || !named.content.ends_with(':') {
                    return None;
                }
                line
            }
        };
        let ends = lines
            .iter()
            .enumerate()
            .skip(id + 1)
            .find(|(_, line)| !line.says_nothing() && line.indent <= lines[id].indent)
            .map_or(lines.len(), |(at, _)| at);
        let body = id + 1..ends;
        let depth = lines[body.clone()]
            .iter()
            .find(|line| !line.says_nothing())
            .map_or(lines[id].indent + 2, |line| line.indent);
        Some(Self {
            text,
            lines,
            id,
            body,
            depth,
        })
    }

    /// The edit that lists one more service, or `Some(None)` where nothing has to be listed.
    fn handed(
        &self,
        takes: usize,
        id: &str,
        rule: &DefinitionFileRule,
    ) -> Option<Option<TextEdit>> {
        let key = |name: &str| {
            self.body
                .clone()
                .filter(|&at| self.lines[at].indent == self.depth)
                .find_map(|at| Some((at, self.lines[at].value_of(name)?)))
        };
        let automatic = match key(&rule.automatic) {
            Some((_, value)) => value.starts_with("true"),
            None => self.automatic_by_default(rule),
        };
        if automatic {
            return Some(None);
        }
        if rule.otherwise.iter().any(|name| key(name).is_some()) {
            return None;
        }
        let reference = format!("{}{id}", rule.reference);
        let at = |offset: usize| TextSize::try_from(offset).ok();
        let Some((line, value)) = key(&rule.arguments) else {
            if takes != 0 {
                return None;
            }
            // Under the class, where a definition has one, and first where its id is the class.
            let after = key(&rule.class).map_or(self.id, |(line, _)| line);
            return Some(Some(TextEdit::insert(
                at(self.lines[after].end())?,
                format!(
                    "\n{}{}: ['{reference}']",
                    " ".repeat(self.depth),
                    rule.arguments
                ),
            )));
        };
        let opens = match value.is_empty() {
            true => self.lines[line + 1..self.body.end]
                .iter()
                .find(|line| !line.says_nothing())
                .filter(|line| line.content.starts_with('['))
                .map(|line| line.start + line.indent),
            false => Some(self.lines[line].end() - value.len()),
        };
        let list = match opens {
            Some(opens) => self.flow(opens)?,
            None => self.block(line)?,
        };
        if list.items.len() != takes {
            return None;
        }
        // Quoted the way the ones beside it are.
        let quote = match list.items.last() {
            Some(last) if last.starts_with('"') => '"',
            _ => '\'',
        };
        Some(Some(TextEdit::insert(
            at(list.after)?,
            format!("{}{quote}{reference}{quote}{}", list.before, list.behind),
        )))
    }

    /// Whether the file says every definition in it is worked out unless it says otherwise.
    fn automatic_by_default(&self, rule: &DefinitionFileRule) -> bool {
        self.lines
            .iter()
            .skip_while(|line| line.value_of("_defaults").is_none())
            .skip(1)
            .take_while(|line| line.says_nothing() || line.indent > self.lines[self.id].indent)
            .any(|line| {
                line.value_of(&rule.automatic)
                    .is_some_and(|value| value.starts_with("true"))
            })
    }

    /// The list whose bracket is at `opens`: `['@a', '@b']`, or an item to a line.
    fn flow(&self, opens: usize) -> Option<Listed<'t>> {
        let ends = self
            .lines
            .get(self.body.end)
            .map_or(self.text.len(), |line| line.start);
        let written = self.text.get(opens..ends)?.strip_prefix('[')?;
        let begins = opens + 1;
        // Where each item starts and ends, counted from the bracket.
        let mut items: Vec<(usize, usize)> = Vec::new();
        let (mut depth, mut quoted, mut from, mut closes) = (0_usize, None, 0, None);
        for (at, ch) in written.char_indices() {
            match (quoted, ch) {
                (Some(open), _) if open == ch => quoted = None,
                (Some(_), _) => {}
                (None, '\'' | '"') => quoted = Some(ch),
                (None, ']') if depth == 0 => {
                    closes = Some(at);
                    break;
                }
                (None, '[' | '{') => depth += 1,
                (None, ']' | '}') => depth = depth.checked_sub(1)?,
                (None, ',') if depth == 0 => {
                    items.push((from, at));
                    from = at + 1;
                }
                // A comment may hold a comma or a bracket of its own.
                (None, '#') => return None,
                (None, _) => {}
            }
        }
        let closes = closes?;
        let behind = written[closes + 1..].lines().next().unwrap_or("").trim();
        if !(behind.is_empty() || behind.starts_with('#')) {
            return None;
        }
        // A comma after the last item is a style, kept.
        let trailing = written[from..closes].trim().is_empty() && !items.is_empty();
        if !trailing && !written[from..closes].trim().is_empty() {
            items.push((from, closes));
        }
        let Some(&(starts, stops)) = items.last() else {
            return Some(Listed {
                items: Vec::new(),
                after: begins,
                before: String::new(),
                behind: "",
            });
        };
        let last = &written[starts..stops];
        let starts = begins + starts + (last.len() - last.trim_start().len());
        // After what is written, and before the space some files leave inside the brackets.
        let after = match trailing {
            true => begins + stops + 1,
            false => begins + written[..stops].trim_end().len(),
        };
        let own_line = self
            .lines
            .iter()
            .rfind(|line| line.start <= starts)
            .filter(|line| line.start > opens);
        let comma = if trailing { "" } else { "," };
        Some(Listed {
            items: items
                .iter()
                .map(|&(from, to)| written[from..to].trim())
                .collect(),
            after,
            before: match own_line {
                Some(line) => format!("{comma}\n{}", " ".repeat(line.indent)),
                None => format!("{comma} "),
            },
            behind: if trailing { "," } else { "" },
        })
    }

    /// The same for `- '@a'` lines, which may be indented no further than the key itself.
    fn block(&self, line: usize) -> Option<Listed<'t>> {
        let mut items = Vec::new();
        let mut indent = None;
        let mut after = 0;
        for &one in &self.lines[line + 1..self.body.end] {
            if one.says_nothing() {
                continue;
            }
            let item = one.content.strip_prefix("- ");
            let depth = match indent {
                Some(depth) => depth,
                None => {
                    item?;
                    indent = Some(one.indent);
                    one.indent
                }
            };
            match item {
                Some(item) if one.indent == depth => items.push(item.trim()),
                // What an item spreads over the lines below it.
                _ if one.indent > depth => {}
                _ => break,
            }
            after = one.end();
        }
        Some(Listed {
            items,
            after,
            before: format!("\n{}- ", " ".repeat(indent?)),
            behind: "",
        })
    }
}
