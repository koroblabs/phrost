//! What a `catch` clause wrote, seen from the code after its `try`.
//!
//! A `catch (E $e)` binds `$e` -- a write like any other, except that it is not an expression and so
//! is in none of the body's write facts. Inside the clause the lookup has always answered it (see
//! `Scope::catch_binding`). After the `try` it answered nothing, so the latest write before the `try`
//! was the whole answer: `$e = null; try { ... } catch (\Exception $e) {}` read as only `null`
//! below, which is the shape Symfony's cache adapters write before testing `$e instanceof
//! \Exception`. What arrives after the `try` is the join: what the name held on the path that threw
//! nothing (or threw past the clauses), and what each clause that falls through bound it to.

use lspkit_arena::IdSlice;
use phrost_hir::{CatchId, FileHir, StmtId, body::StmtData};
use phrost_model::{TextRange, TextSize};

use crate::{scope::Scope, walk::NeverReturns};

/// The clauses of one `try` that bind a name and fall through to the code after it.
pub(crate) struct Caught {
    /// Where the first such clause starts: anything the name was given at or after this replaces
    /// the join.
    pub(crate) start: TextSize,
    /// Just before the clauses, where the path that threw nothing has its value.
    pub(crate) before: TextSize,
    /// The end of each clause that falls through, where the name holds what that clause hands on
    /// -- its caught type, or what the clause's body made of it: `catch (\Throwable $th) {
    /// $this->assertInstanceOf(Partial::class, $th); }` hands on a `Partial`.
    pub(crate) ends: Vec<TextSize>,
    /// Whether the `try` body leaves on every path, so that only a clause reaches the code after:
    /// `try { ...; $this->fail(); } catch (\Throwable $th) { ... }`.
    pub(crate) body_leaves: bool,
    /// The name, as the clause spells it.
    pub(crate) name: phrost_model::Name,
}

impl Scope {
    /// The latest `try` on the way to `offset` whose clauses bind `name` and fall through.
    ///
    /// "On the way" by the statement lists that enclose the position, so a `try` in the other arm
    /// of an `if` is not one -- it is written earlier and never ran on this path.
    pub(crate) fn caught_before(
        &self,
        hir: &FileHir,
        offset: TextSize,
        name: &str,
        never: NeverReturns<'_>,
    ) -> Option<Caught> {
        let mut found = None;
        Self::visit_caught(
            hir,
            hir.body(self.body()).statements,
            offset,
            name,
            never,
            &mut found,
        );
        found.flatten()
    }

    /// `found` is `Some(None)` when the latest `try` binds the name in a way this cannot join.
    fn visit_caught(
        hir: &FileHir,
        list: IdSlice<StmtId>,
        offset: TextSize,
        name: &str,
        never: NeverReturns<'_>,
        found: &mut Option<Option<Caught>>,
    ) {
        for &id in hir.stmt_list(list) {
            let statement = hir.stmt(id);
            let range = statement.range();
            if range.end() <= offset {
                if let StmtData::Try { body, catches, .. } = statement
                    && let Some(mut caught) = Self::clauses(hir, *catches, name, never)
                {
                    if let Some(caught) = caught.as_mut() {
                        caught.body_leaves = crate::walk::always_leaves(hir, *body, never);
                    }
                    *found = Some(caught);
                } else if let Some(nested) = Self::latest_nested(hir, statement, name, never) {
                    *found = Some(nested);
                }
                continue;
            }
            // Only the list the position is in: the other arm of an `if` is written earlier and
            // never ran on this path.
            if range.contains(offset)
                && let Some(child) = Self::lists_of(hir, statement)
                    .into_iter()
                    .find(|&child| Self::list_holds(hir, child, offset))
            {
                Self::visit_caught(hir, child, offset, name, never, found);
            }
            return;
        }
    }

    /// The latest `try` binding `name` anywhere inside a statement the position is past: a loop,
    /// an `if`, a block. `$error = null; while ($n--) { try { ... } catch (\Exception $error) {} }
    /// throw $error;` -- the clause is in the loop, and looking only at the statements on the way
    /// read the name below it as the `null` alone, and `throw` of it as throwing nothing.
    ///
    /// Such a `try` may not have run at all, so its body leaving says nothing about the code after
    /// it, and what the path that skipped it held is read where the clauses begin -- inside the
    /// construct, which is where the value from before it arrives, joined with what the loop
    /// carried round.
    fn latest_nested(
        hir: &FileHir,
        statement: &StmtData,
        name: &str,
        never: NeverReturns<'_>,
    ) -> Option<Option<Caught>> {
        let mut latest = None;
        for list in Self::lists_of(hir, statement) {
            for &id in hir.stmt_list(list) {
                let inner = hir.stmt(id);
                let caught = match inner {
                    StmtData::Try { catches, .. } => Self::clauses(hir, *catches, name, never)
                        .or_else(|| Self::latest_nested(hir, inner, name, never)),
                    _ => Self::latest_nested(hir, inner, name, never),
                };
                if caught.is_some() {
                    latest = caught;
                }
            }
        }
        latest
    }

    /// The clauses of one `try` that bind `name`: `None` when none does, `Some(None)` when one does
    /// and cannot be read.
    fn clauses(
        hir: &FileHir,
        catches: IdSlice<CatchId>,
        name: &str,
        never: NeverReturns<'_>,
    ) -> Option<Option<Caught>> {
        let binding = hir
            .catch_list(catches)
            .iter()
            .map(|&catch| hir.catch(catch))
            .filter(|data| {
                data.variable
                    .as_ref()
                    .is_some_and(|bound| bound.as_str() == name)
            })
            .collect::<Vec<_>>();
        let first: TextRange = binding.first()?.range;
        let bound = binding.first()?.variable.clone()?;
        let mut ends = Vec::with_capacity(binding.len());
        for data in binding {
            // A clause that leaves -- rethrows, returns -- hands nothing to the code after.
            if crate::walk::always_leaves(hir, data.body, never) {
                continue;
            }
            // On the closing brace, which is still inside the clause.
            ends.push(data.range.end().checked_sub(TextSize::from(1))?);
        }
        if ends.is_empty() {
            return None;
        }
        Some(Some(Caught {
            start: first.start(),
            before: first.start().checked_sub(TextSize::from(1))?,
            ends,
            body_leaves: false,
            name: bound,
        }))
    }

    /// Whether `offset` lies within the statements of `list`.
    fn list_holds(hir: &FileHir, list: IdSlice<StmtId>, offset: TextSize) -> bool {
        let statements = hir.stmt_list(list);
        match (statements.first(), statements.last()) {
            (Some(&first), Some(&last)) => {
                hir.stmt(first).range().start() <= offset && offset <= hir.stmt(last).range().end()
            }
            _ => false,
        }
    }

    /// The statement lists one statement holds, in the order they are written.
    fn lists_of(hir: &FileHir, statement: &StmtData) -> Vec<IdSlice<StmtId>> {
        match statement {
            StmtData::If {
                then_branch,
                else_branch,
                ..
            } => vec![*then_branch, *else_branch],
            StmtData::Foreach { body, .. }
            | StmtData::While { body, .. }
            | StmtData::For { body, .. }
            | StmtData::Block { body, .. } => vec![*body],
            StmtData::Try {
                body,
                catches,
                finally,
                ..
            } => std::iter::once(*body)
                .chain(hir.catch_list(*catches).iter().map(|&c| hir.catch(c).body))
                .chain(std::iter::once(*finally))
                .collect(),
            StmtData::Switch { cases, .. } => hir
                .switch_case_list(*cases)
                .iter()
                .map(|&case| hir.switch_case(case).body)
                .collect(),
            StmtData::Expr { .. }
            | StmtData::Return { .. }
            | StmtData::Leave { .. }
            | StmtData::Annotation { .. }
            | StmtData::Unmodelled { .. }
            | StmtData::Bind { .. } => Vec::new(),
        }
    }
}
