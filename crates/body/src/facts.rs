//! What a body's tree fixes about writes and guards, derived once per file revision.
//!
//! [`crate::reach`] says what it means for a write to reach a position and how surely, and the
//! guard visitors in [`crate::walk`] say which conditions hold at one. Both used to be answered by
//! walking every expression of the enclosing body for every position asked about -- and a
//! diagnostics pass asks about every position in the file, so a body was walked once per use of
//! every name in it. Measured on the generated 1 500-line file that is the worst case, those walks
//! were half of what a publish cost.
//!
//! The rules have two halves, and only one of them is about the position. Which writes a body
//! holds, which branch each sits in, whether a branch can be left, whether a `switch` arm falls
//! through, which conditions guard which spans: all of that is the tree's. What the position
//! decides is whether it is inside a given span, which is a range test. So the tree's half is
//! derived here once, as a list of write sites each carrying its chain of enclosing branches, and a
//! list of guards each carrying the span it holds over; a lookup is then a few range tests per
//! candidate instead of a walk.
//!
//! The rules themselves are stated in `reach.rs` and `walk.rs`, whose walks are kept as the oracle
//! the tests compare this against over every write and every position of every fixture. A rule
//! changed there has to be changed here, and the test is what says so.

use lspkit_arena::IdSlice;
use phrost_hir::{
    BodyId, Derived, ExprId, FileHir, MemberKind, ParamId, StmtId,
    body::{ExprData, LiteralKind, LogicalOp, StmtData, UnmodelledKind},
};
use phrost_model::{Name, TextRange, TextSize};

use crate::{
    reach::{Reach, handles},
    walk::{
        NeverReturns, any_call_leaves, branch_range, expression_range, leaves, visit_expression,
    },
};

mod arms;
mod building;
mod expressions;
mod guards;
mod reading;

/// Everything [`BodyFacts`] knows about one body.
#[derive(Default, Debug)]
struct OneBody {
    /// Every assignment, in the order the reach walk visits them.
    writes: Vec<WriteSite>,
    /// Every target of an `unset(...)`, in the same order. Apart from `writes` because only a reader
    /// of an array's keys asks about them: to every other reader of a write, `unset($row['tmp'])`
    /// rebinding `$row` would drop a guard the statement did nothing to.
    unsets: Vec<WriteSite>,
    /// Every method call, with the variable under its receiver as the root -- see
    /// [`BodyFacts::method_calls`]. A write site's shape because the question asked of one is a
    /// write's: whether control can come from it to a position.
    method_calls: Vec<WriteSite>,
    /// Every variable a call fills by reference where lowering knows it does --
    /// `ExprData::FunctionCall::written_back` -- with the argument as the site's expression and
    /// the call's range. See [`BodyFacts::written_back`].
    written_back: Vec<WriteSite>,
    /// Every variable handed to a call as an argument of its own, whatever the callee does with it,
    /// with the argument as the site's expression and the call's range -- see
    /// [`BodyFacts::handed_over`].
    handed_over: Vec<WriteSite>,
    /// Every variable written through in a way the slot readers do not follow, sorted: one a
    /// reference is taken of (`$alias = &$rows`) and one a destructuring writes a slot of (`[$row['a'],
    /// $row['b']] = ...`). See [`BodyFacts::written_unseen`].
    written_unseen: Vec<Box<str>>,
    /// Every variable the body assigns `[]` to, sorted: the only names `handed_over` is kept for,
    /// since only a name bound to the empty array asks which calls may have filled it.
    emptied: Vec<Box<str>>,
    /// Indices into `writes`, ordered by where each write starts -- see [`BodyFacts::writes_within`].
    writes_by_start: Vec<u32>,
    /// Every variable name written inside a `foreach` target of this body, sorted -- the prefilter
    /// in front of the walks that find a loop binding a name. See [`BodyFacts::foreach_may_bind`].
    foreach_names: Vec<Box<str>>,
    /// Every variable a `foreach` of this body iterates *by reference*, sorted -- the prefilter in
    /// front of the walk that finds what such a loop wrote back. See
    /// [`BodyFacts::iterated_by_reference`].
    by_reference_subjects: Vec<Box<str>>,
    /// Every statement of the body in the order the statement walk meets them, and their spans
    /// nested -- see [`BodyFacts::innermost_statement`].
    statements: Vec<StmtId>,
    statement_spans: crate::range_nest::RangeNest,
    /// Every `/** @var T $x */` statement, by where it starts: the name, the start, the type.
    annotations: Vec<(Name, TextSize, phrost_hir::TypeRefId)>,
    /// Indices into `writes` in the body's own order, per variable a write is rooted at, and the
    /// writes rooted at none -- see [`BodyFacts::writes_that_may_root_at`].
    in_order_by_root: std::collections::HashMap<Box<str>, Vec<u32>>,
    rootless: Vec<u32>,
    /// The same, per variable a write is rooted at -- see [`BodyFacts::writes_rooted_at`].
    writes_by_root: std::collections::HashMap<Box<str>, Vec<u32>>,
    /// Per variable, every variable the values assigned to it read, sorted -- a compound
    /// assignment's own target among them. See [`BodyFacts::read_by_writes_of`].
    ///
    /// Built the first time something asks, which is a loop carrying a write -- most bodies never
    /// do, and walking every assigned value of every body for them cost a full pass.
    reads_by_root: std::sync::OnceLock<std::collections::HashMap<Box<str>, Vec<Box<str>>>>,
    /// Every `if`, `while` and `for` condition with the span it guards, in the order the guard walk
    /// emits them: an outer guard before what it encloses.
    if_guards: Vec<Guard>,
    /// The spans `if_guards` cover, nested -- see [`BodyFacts::if_guards_at`].
    if_guard_spans: crate::range_nest::RangeNest,
    /// The `if_guards` whose condition is a flag `&&` something else, the prefilter in front of the
    /// walk that reads one where the flag holds again -- see [`BodyFacts::flag_guards`].
    flag_guards: Vec<Guard>,
    /// Every `&&`, `||` and ternary condition with the operand it guards, in expression order.
    operand_guards: Vec<Guard>,
    /// The spans `operand_guards` cover, nested.
    operand_guard_spans: crate::range_nest::RangeNest,
    /// Names a closure in this body captured *by reference*.
    ///
    /// `$found = null; $rows->each(function () use (&$found) { $found = $row; }); $found->id;` is
    /// the shape, and the write is not in this body at all -- it is in the closure's, and it runs
    /// whenever the callee decides. So what the name holds here is not what the visible assignments
    /// say: reading them alone answered *definitely null* and reported the line that uses it.
    ///
    /// With where that starts to be true: the closure's own start, or the start of the outermost
    /// loop of this body around it, where a closure made on an earlier pass may run before the
    /// line that makes the next one. Above that nothing the closure writes can have happened yet.
    captured_by_reference: Vec<(Name, TextSize)>,
    /// Where every `break` and `continue` of the body starts, in order -- see
    /// [`BodyFacts::overwrites`].
    jumps: Vec<TextSize>,
}

/// One assignment and where it sits.
#[derive(Debug)]
pub(crate) struct WriteSite {
    pub(crate) expr: ExprId,
    pub(crate) range: TextRange,
    /// The variable at the bottom of the target -- `$rows` for `$rows['a']['b'] = 1` and `$this`
    /// for `$this->count = 0` -- or none, for a target with no variable under it.
    pub(crate) root: Option<Name>,
    /// The branches enclosing the write, outermost first.
    chain: Box<[usize]>,
}

impl WriteSite {
    /// Whether this may write through the named variable: it does, or its target has no variable
    /// under it that this could tell -- a static property, a target too odd to read -- in which case
    /// the reader's own precise test decides, as it did for every write before there was a filter.
    pub(crate) fn rooted_at(&self, name: &str) -> bool {
        self.root.as_ref().is_none_or(|root| root.as_str() == name)
    }
}

/// A condition that holds over a span of the body, and with which polarity.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Guard {
    pub(crate) condition: ExprId,
    /// A `case` value the condition is compared with, so that the guard is `condition ==
    /// against` -- `switch ($x::class) { case Foo::class: ... }` writes no comparison for the
    /// guard to point at. `None` for every guard that is its own condition.
    pub(crate) against: Option<ExprId>,
    pub(crate) over: TextRange,
    pub(crate) positive: bool,
    /// Where the claim starts to hold, when that is not where the condition ends.
    ///
    /// A `for` runs its step between the condition's text and the body's, but *after* the body:
    /// `for ($c = $n->up; $c !== null; $c = $c->up) { $c->m(); }` tests the `$c` the step wrote.
    /// Ranked from the condition's end, the step's write was the later of the two and the body read
    /// the step's `?N`. `None` for every guard whose condition is the last thing before its span.
    pub(crate) holds_from: Option<TextSize>,
    /// A span whose writes to the subject void the claim, though they are written after it.
    ///
    /// The step of a `for` runs after the body, so the condition that held at the body's start
    /// holds at the step only if the body left the value alone -- and the body's text is later than
    /// the step's, where no ranking by position would see it.
    pub(crate) voided_by_writes_in: Option<TextRange>,
}

impl Guard {
    /// Where the claim starts to hold, which is what a guard is ranked against a write by.
    pub(crate) fn holds_from(&self, hir: &FileHir) -> TextSize {
        self.holds_from
            .unwrap_or_else(|| hir.expr(self.condition).range().end())
    }
}

/// Whether a shared branch runs once -- a `catch` -- or again on every pass of a loop, and then what
/// of the loop's header runs again with it.
enum Pass {
    Once,
    Repeats {
        again: Option<TextRange>,
    },
    /// A `do ... while` body: it repeats, and its first pass is not conditional.
    RunsFirst {
        again: Option<TextRange>,
    },
}

/// One branch a write can sit in, and what a position elsewhere means for the write.
///
/// Each variant is one arm of the `match` in `reach::reaching_statements` or `record_branches`,
/// with the offset-free half of its rule kept here and the range tests done at lookup.
#[derive(Debug)]
enum Node {
    /// A branch of a construct: an `if` arm, a loop body, a `catch`, a `match` arm, a ternary arm,
    /// the right operand of `??` or `&&`.
    Branch {
        range: TextRange,
        construct: TextRange,
        /// Whether taking this branch rules the others out -- see `reach::Sibling`.
        exclusive: bool,
        /// Whether control cannot come back out of it, counting only what leaves the *function*.
        leaves: Leaving,
        /// The same, counting a `break` or `continue` as leaving too.
        ///
        /// Which of the two answers depends on where the position is, which is the half the tree
        /// cannot settle: a `break` written in a branch leaves past every position still inside the
        /// loop it breaks out of, and reaches every position after it. So both are derived once and
        /// [`BodyFacts::reach_of`] picks per write.
        escapes: Leaving,
        /// The same, counting a `break` and not a `continue`: whether control can get back round
        /// to the top of the loop from this branch, which is what [`BodyFacts::carried_from`] asks.
        stops: Leaving,
        /// Whether the construct runs its branch more than once.
        ///
        /// A loop body, and nothing else -- a `catch` shares its shape and does not repeat. What it
        /// buys is the one direction a position walk cannot see: a write *below* a read, in the
        /// same loop body, ran on the pass before. `$lowest = NULL; foreach (...) { ... $lowest->m()
        /// ... $lowest = $grade; }` is how every find-the-best loop in PHP is written, and reading
        /// only the writes above the cursor answered that `$lowest` was certainly null.
        repeats: bool,
        /// The part of a loop's header that runs again before every pass -- a `while` condition,
        /// a `for` condition and step -- which a write in the body reaches on the pass after it as
        /// surely as a read below that write does. `$h = NULL; while ($h === NULL) { $h = next(); }`
        /// read `$h` in the condition as certainly null, and the guard there as always true.
        ///
        /// Not yet past a `for` init that writes the same name: the carried write arrives at the
        /// loop's start, which is where the reader resolves what the name held before it, and the
        /// init's certain write sits after that and outranks it -- a limit shared with a read in
        /// the body, and one that needs the arrival and the lookup position told apart.
        again: Option<TextRange>,
        /// How far into the branch control certainly gets whenever the construct is reached at
        /// all: a `do ... while` body runs before its condition is ever tested, up to the first
        /// statement that can leave it. `None` for every branch that may be skipped outright.
        ///
        /// A write before that point ran on every path that got past the loop, so it is no more
        /// conditional than one written beside it: `$seen = []; do { $seen[$n->name] = $n; } while
        /// ($n = $n->parent);` leaves something in `$seen`, and reading the write as one that may
        /// not have run said the array might still be empty.
        runs_first: Option<TextSize>,
    },
    /// A loop header's per-pass parts -- `foreach` targets, `for` conditions and step -- which are
    /// as conditional as the body they run for, without ruling anything out.
    HeaderOf {
        body: Option<TextRange>,
        from: TextSize,
    },
    /// The body of a `try`, conditional only from one of its handlers.
    TryBody { try_stmt: StmtId, from: TextSize },
    /// An arm of a `switch`, exclusive only as far as the arms between it and the position do not
    /// fall through.
    SwitchArm {
        switch: StmtId,
        construct: TextRange,
        index: usize,
        range: Option<TextRange>,
        leaves: Leaving,
    },
}

/// Whether control can come back out of a list of statements, as far as the tree alone can tell.
///
/// The tree decides `return`, `throw` and `exit`. A bare call statement it cannot: `abort();` leaves
/// only if `abort` is declared `: never`, and that is written in whatever file declares it, which
/// this layer does not read. So the tree's half is settled here once per revision, and the one case
/// it cannot settle is kept as the question -- put to the reader's oracle at lookup, where
/// `Scope::narrowing_at` already puts the same question for a guard clause. Cheap on both sides: the
/// oracle rejects nearly every call by name before resolving anything, and the walk it is asked over
/// follows one statement at each level.
#[derive(Debug)]
enum Leaving {
    /// Every path leaves, by syntax alone.
    Always,
    /// Some path falls through, and no call written in it could change that.
    Falls,
    /// Falls through unless a call in a deciding position never returns.
    Ask {
        statements: IdSlice<StmtId>,
        exits: crate::walk::Exits,
    },
}

impl Leaving {
    fn of(hir: &FileHir, statements: IdSlice<StmtId>, break_escapes: bool) -> Self {
        Self::counting(hir, statements, crate::walk::Exits::both(break_escapes))
    }

    fn counting(hir: &FileHir, statements: IdSlice<StmtId>, exits: crate::walk::Exits) -> Self {
        use crate::walk::leaves_counting;
        if leaves_counting(hir, statements, exits, &|_, _| false) {
            Self::Always
        } else if leaves_counting(hir, statements, exits, &any_call_leaves) {
            Self::Ask { statements, exits }
        } else {
            Self::Falls
        }
    }

    fn holds(&self, hir: &FileHir, never: NeverReturns<'_>) -> bool {
        match self {
            Self::Always => true,
            Self::Falls => false,
            Self::Ask { statements, exits } => {
                crate::walk::leaves_counting(hir, *statements, *exits, never)
            }
        }
    }
}

/// What `reaching_cases` needs of each arm: where it is, and whether it stops a fall-through.
#[derive(Debug)]
struct Arm {
    range: Option<TextRange>,
    leaves_with_break: Leaving,
}

/// A method, hook, function or file scope: what `Scope::enclosing_declaration` considers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Declaration {
    pub(crate) params: IdSlice<ParamId>,
    pub(crate) body: BodyId,
    /// The body's own range, and `None` for a declaration that has no body.
    pub(crate) range: Option<TextRange>,
    /// Everything the declaration can be reached from: its parameters' names and its body.
    ///
    /// The prefilter `Scope::enclosing_declaration` tests before its exact rule, which reads every
    /// parameter. It is asked per position resolved, of every declaration in the file.
    pub(crate) reach: Option<TextRange>,
}

#[derive(Default, Debug)]
pub(crate) struct BodyFacts {
    bodies: Vec<(BodyId, OneBody)>,
    nodes: Vec<Node>,
    switches: Vec<(StmtId, Vec<Arm>)>,
    /// Every function-like declaration, in the order the scan over classes, functions and file
    /// scope considered them -- the order decides which of two equally wide declarations wins.
    declarations: Vec<Declaration>,
    /// The declarations' reaches, nested -- see [`BodyFacts::declarations_reaching`].
    reaches: crate::range_nest::RangeNest,
    /// Every exclusive construct's arms, keyed by where the construct begins -- see
    /// [`BodyFacts::exclusive_arms`].
    arms_by_start: rustc_hash::FxHashMap<TextSize, Vec<usize>>,
    /// Every `do ... while`: its condition, the body it sends control back into, and where the loop
    /// starts -- see [`BodyFacts::carried_from`]. The condition is written after the body and runs
    /// before every pass but the first, which no branch node can say: it is not a branch, since it
    /// always runs.
    tested_last: Vec<(TextRange, TextRange, TextSize, ExprId)>,
}

/// The `true` or `false` a `match` subject was written as, and nothing else.
///
/// `match (true)` is the idiom; `match (false)` is the same shape read the other way round and
/// costs one line to support. A subject that is anything else compares values rather than testing
/// conditions.
fn literal_bool(hir: &FileHir, subject: ExprId) -> Option<bool> {
    match hir.expr(subject) {
        ExprData::Literal {
            kind: LiteralKind::True,
            ..
        } => Some(true),
        ExprData::Literal {
            kind: LiteralKind::False,
            ..
        } => Some(false),
        _ => None,
    }
}

/// The variable at the bottom of an assignment target, if there is one.
///
/// Through indexing, property access, a method call's receiver and a reference, because
/// `$rows['a'] = 1`, `$this->n = 0`, `$this->bag()->n = 0` and `&$item = ...` all write through the
/// variable underneath -- the same base `path_of` roots a slot at, which is what every reader of
/// writes filters by before asking `bound_by` about the local or `covers_slot` about the slot. A
/// target this cannot see through is `None`, and a `None` passes every filter.
fn write_root(hir: &FileHir, target: ExprId) -> Option<Name> {
    match hir.expr(target) {
        ExprData::Variable { name, .. } => Some(name.clone()),
        ExprData::Reference { value, .. } => write_root(hir, *value),
        ExprData::Index { base, .. } => write_root(hir, *base),
        ExprData::PropertyAccess { receiver, .. } | ExprData::MethodCall { receiver, .. } => {
            write_root(hir, *receiver)
        }
        _ => None,
    }
}
