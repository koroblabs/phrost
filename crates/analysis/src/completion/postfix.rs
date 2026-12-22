//! `$orders.foreach`: a statement written after the value it is about.
//!
//! Only where the value is the whole statement so far. `$orders.fo` is a concatenation to PHP, and
//! one whose result nothing takes is not something anybody writes -- while in `echo $a.fo` it is, so
//! nothing is offered there.
//!
//! Only once a letter is typed: what is replaced is that word, with the value and the dot taken away
//! by an edit beside it, and the protocol refuses two edits that share a place. With no word yet the
//! first is an insertion right where the second ends.

use phrost_model::{SymbolKind, TextRange, TextSize, matches_loosely, short_name};
use phrost_view::{ChainedValue, IndexView};

use super::{
    CompletionItem, CompletionList, Insertion,
    chain::{chain_root, chain_steps},
};
use crate::{
    context::{Receiver, ReceiverRoot, ReceiverStep, ScannedKey, StepKind},
    stub::{Layout, null_as_written},
    variable_names::{camel, is_a_name, lowered, named_for, without_its_verb},
};

/// The statements that can be made of the value written over `value`, which ends at its dot.
pub(super) fn postfixes(
    view: &IndexView<'_>,
    offset: TextSize,
    receiver: &Receiver,
    value: TextRange,
    typed: &str,
) -> CompletionList {
    let mut list = CompletionList {
        is_complete: true,
        ..CompletionList::default()
    };
    let (Some(text), Some(root)) = (view.current_text(), chain_root(&receiver.root)) else {
        return list;
    };
    // A template's statements are its own directives.
    if view.comment_at(offset).is_some() || view.is_template() {
        return list;
    }
    let steps = chain_steps(receiver);
    let known = view.chained_value(value.end(), root, &steps);
    let writer = Writer {
        view,
        written: &text[value],
        receiver,
        layout: Layout::at(text, value.start()),
        at: value.end(),
    };
    list.items = writer
        .statements(&known)
        .into_iter()
        .filter(|(label, ..)| matches_loosely(label, typed))
        .map(|(label, detail, insertion)| CompletionItem {
            label: label.to_owned(),
            kind: SymbolKind::Keyword,
            detail: Some(detail),
            describe: None,
            deprecated: false,
            insert: Some(Insertion {
                // The dot with it.
                also_removes: Some(TextRange::new(
                    value.start(),
                    value.end() + TextSize::of('.'),
                )),
                ..insertion
            }),
            call: None,
            import: None,
            demoted: false,
        })
        .collect();
    list
}

struct Writer<'a, 'view> {
    view: &'a IndexView<'view>,
    /// The value as it stands in the file.
    written: &'a str,
    receiver: &'a Receiver,
    layout: Layout,
    at: TextSize,
}

impl Writer<'_, '_> {
    /// Each as its label, what it writes in short, and what it writes.
    fn statements(&self, known: &ChainedValue) -> Vec<(&'static str, String, Insertion)> {
        let value = self.written;
        let mut out = Vec::new();
        if known.walks {
            let item = self.item_name(known);
            out.push(self.block("foreach", format!("foreach ({value} as ${item})")));
            out.push(self.block(
                "foreachKey",
                format!("foreach ({value} as $key => ${item})"),
            ));
        }
        out.push(self.block("if", format!("if ({value})")));
        out.push(self.block("ifNot", format!("if (!{value})")));
        if known.may_be_null {
            let null = null_as_written(self.view);
            out.push(self.block("ifNull", format!("if ({value} === {null})")));
            out.push(self.block("ifNotNull", format!("if ({value} !== {null})")));
        }
        out.push(Self::line("return", format!("return {value};")));
        if known.throws {
            out.push(Self::line("throw", format!("throw {value};")));
        }
        // A variable of its own for what already is one says nothing.
        let already_one = self.receiver.steps.is_empty()
            && !matches!(self.receiver.root, ReceiverRoot::Function { .. });
        if !already_one {
            let class = || {
                known
                    .class
                    .as_ref()
                    .and_then(|class| named_for(class.as_str()))
            };
            let name = self.value_name().or_else(class);
            let name = self.unused(name.as_deref().unwrap_or("value"));
            out.push(Self::line("var", format!("${name} = {value};")));
        }
        out
    }

    /// A header and its block, the cursor inside.
    fn block(&self, label: &'static str, header: String) -> (&'static str, String, Insertion) {
        let (block, cursor) = self.layout.block();
        let insertion = Insertion {
            text: format!("{header} {block}"),
            cursor: Some(header.len() + 1 + cursor),
            also_removes: None,
        };
        (label, Self::on_one_line(&header), insertion)
    }

    fn line(label: &'static str, statement: String) -> (&'static str, String, Insertion) {
        (
            label,
            Self::on_one_line(&statement),
            Insertion::plain(statement),
        )
    }

    /// A chain broken over lines, as a row of the list can show it.
    fn on_one_line(code: &str) -> String {
        code.lines().map(str::trim).collect()
    }

    /// What one pass of a loop is called: one of what the value is named for, or else its class.
    fn item_name(&self, known: &ChainedValue) -> String {
        let one = self.value_name().and_then(|name| singular(&name));
        let class = known
            .element
            .as_ref()
            .and_then(|class| named_for(class.as_str()));
        let free = |name: &String| {
            !matches!(&self.receiver.root, ReceiverRoot::Local(local) if local == name)
                && !self.view.local_is_read_after(self.at, name)
        };
        [one, class, Some("item".to_owned())]
            .into_iter()
            .flatten()
            .find(free)
            .unwrap_or_else(|| self.unused("item"))
    }

    /// What the value is named, by the last thing written in it.
    fn value_name(&self) -> Option<String> {
        self.name_after(&self.receiver.steps)
    }

    fn name_after(&self, steps: &[ReceiverStep]) -> Option<String> {
        let Some((last, before)) = steps.split_last() else {
            return match &self.receiver.root {
                ReceiverRoot::Local(name) => Some(name.clone()),
                // `array_keys($rows)` holds keys.
                ReceiverRoot::Function { name, .. } => {
                    let name = short_name(name);
                    without_its_verb(name.strip_prefix("array_").unwrap_or(name))
                }
                _ => None,
            };
        };
        match last {
            ReceiverStep::Member {
                name,
                kind: StepKind::Constant,
                ..
            } => Some(camel(name)),
            ReceiverStep::Member { name, .. } => without_its_verb(name),
            ReceiverStep::Element(Some(ScannedKey::Literal(key))) if is_a_name(key) => {
                Some(lowered(key))
            }
            // `$rows[$id]` is a row.
            ReceiverStep::Element(_) => self.name_after(before).and_then(|name| singular(&name)),
            ReceiverStep::Invoked => None,
        }
        .filter(|name| is_a_name(name))
    }

    /// The name, or the first numbered form of it nothing in scope holds.
    fn unused(&self, wanted: &str) -> String {
        let taken = self.view.locals_in_scope(self.at);
        let free = |name: &String| !taken.iter().any(|held| **held == **name);
        std::iter::once(wanted.to_owned())
            .chain((2..).map(|nth| format!("{wanted}{nth}")))
            .find(free)
            .unwrap_or_default()
    }
}

/// One of what a plural names, or nothing for a word that is not one.
///
/// English as names are written in code, and no more: a word read wrong costs one rename.
fn singular(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let ends = |tails: &[&str]| tails.iter().any(|tail| lower.ends_with(tail));
    let without = |tail: usize, instead: &str| {
        name.get(..name.len() - tail)
            .filter(|rest| !rest.is_empty())
            .map(|rest| format!("{rest}{instead}"))
    };
    if ends(&["children"]) {
        return without("ren".len(), "");
    }
    if ends(&["people"]) {
        return without("ople".len(), "rson");
    }
    if ends(&["series", "news", "ss", "us", "is"]) {
        return None;
    }
    if ends(&["ies"]) {
        return without("ies".len(), "y");
    }
    if ends(&["sses", "shes", "ches", "xes", "uses"]) {
        return without("es".len(), "");
    }
    if ends(&["s"]) {
        return without("s".len(), "");
    }
    None
}
