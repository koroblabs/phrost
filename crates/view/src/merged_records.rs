//! What `array_merge` makes of arrays whose every key is written out.
//!
//! The declaration says `array<K, V>` of its arguments, and a template bound to an argument's own
//! type hands a record back as the bare `array` -- deliberately, because a shape passed somewhere is
//! too precise a claim to carry across a call that may have put more in (see the `ArgumentType`
//! branch). `array_merge` is the one call whose result *is* known key by key when its arguments
//! are: PHP's own rule, which no docblock can state, is that a string key from a later argument
//! overwrites an earlier one and every integer key is renumbered from zero in order.
//!
//! So `array_merge(['method' => 'datetime'], ['expected' => 1])` is
//! `array{method: non-falsy-string, expected: int}`, where it read as whichever record the union of
//! arguments ended at. PHPStan merges the same way. Only when every argument is a record and none is
//! spread: one map, list or unknown among them and the keys are no longer all known, and the
//! declaration stands.

use phrost_hir::FileHir;
use phrost_model::{Name, TextSize};

use crate::{resolve::Held, view::IndexView};

/// The functions that merge arrays by PHP's rule. A list, so the next one is a line here.
const MERGES_BY_KEY: &[&str] = &["array_merge"];

impl IndexView<'_> {
    /// The record a merging call makes of records, or nothing for any other call or argument.
    pub(crate) fn merged_records(
        &self,
        offset: TextSize,
        hir: &FileHir,
        callee: &str,
        call: phrost_body::CallSource,
        budget: u8,
    ) -> Option<Held> {
        if !MERGES_BY_KEY
            .iter()
            .any(|name| callee.eq_ignore_ascii_case(name))
        {
            return None;
        }
        let phrost_hir::body::ExprData::FunctionCall { args, .. } = hir.expr(call.expr()?) else {
            return None;
        };
        let written = hir.expr_list(*args);
        if written.is_empty() {
            return None;
        }
        let mut fields: Vec<(Name, Held)> = Vec::new();
        let mut next: usize = 0;
        for &argument in written {
            // A positional argument may be written bare or wrapped; a spread or a named one is
            // not a merge whose order this can read.
            let value = match hir.expr(argument) {
                phrost_hir::body::ExprData::Argument {
                    value,
                    spread: false,
                    name: None,
                    ..
                } => *value,
                phrost_hir::body::ExprData::Argument { .. } => return None,
                _ => argument,
            };
            let path = phrost_body::value_path_of(hir, value)?;
            let record = Self::one_record(self.resolve_path(offset, hir, &path, budget)?)?;
            for (key, held) in record {
                if phrost_model::is_an_integer_key(key.as_str()) {
                    fields.push((phrost_model::slot_name(next)?, held));
                    next = next.checked_add(1)?;
                    continue;
                }
                match fields.iter_mut().find(|(written, _)| *written == key) {
                    Some((_, old)) => *old = held,
                    None => fields.push((key, held)),
                }
            }
        }
        Some(Held::Record(fields.into_boxed_slice()))
    }

    /// A record, or a union of records naming the same keys in the same order read as one -- each
    /// key holding what any of them holds there. `foreach ($methods as $method)` over a list of
    /// literals is that union, and every row names `method` and `type`. Records that disagree about
    /// their keys are not one shape, and nothing is answered.
    fn one_record(held: Held) -> Option<Vec<(Name, Held)>> {
        match held {
            Held::Record(record) => Some(record.into_vec()),
            Held::OneOf(operands) => {
                let mut operands = operands.into_vec().into_iter();
                let mut joined: Vec<(Name, Vec<Held>)> = match operands.next()? {
                    Held::Record(first) => first
                        .into_vec()
                        .into_iter()
                        .map(|(key, held)| (key, vec![held]))
                        .collect(),
                    _ => return None,
                };
                for operand in operands {
                    let Held::Record(record) = operand else {
                        return None;
                    };
                    if record.len() != joined.len() {
                        return None;
                    }
                    for ((key, held), (seen, values)) in
                        record.into_vec().into_iter().zip(&mut joined)
                    {
                        if key != *seen {
                            return None;
                        }
                        values.push(held);
                    }
                }
                Some(
                    joined
                        .into_iter()
                        .map(|(key, values)| (key, Self::one_of(values)))
                        .collect(),
                )
            }
            _ => None,
        }
    }
}
