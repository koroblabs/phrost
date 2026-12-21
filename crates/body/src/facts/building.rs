//! Deriving a body's facts once per revision: the walk over its statements, the branch nodes it
//! records, and what a closure captures by reference.

use super::*;

/// What stops a write coming round a loop: a `break`, and not the `continue` that brings it there.
const STOPS: crate::walk::Exits = crate::walk::Exits {
    breaks: true,
    continues: false,
};

impl BodyFacts {
    pub(super) fn build(hir: &FileHir) -> Self {
        let mut facts = Self::default();
        // A declaration with no body is a scope all the same: an `interface`'s method and an
        // `abstract` one bind parameters, and leaving them out left document highlight, rename,
        // references and goto-type-definition dead on the one word a person reads an API by. What
        // they get is the file's empty body, so every reader that walks a scope's statements finds
        // an empty list rather than learning what a missing body means -- and a `None` range, so
        // the only way to reach one is by standing on a parameter's name.
        let mut declare = |params, body: Option<BodyId>| {
            let range = body.map(|body| hir.body(body).range);
            let reach = hir
                .param_list(params)
                .iter()
                .map(|&id| hir.param(id).name_range)
                .chain(range)
                .reduce(|one, other| one.cover(other));
            facts.declarations.push(Declaration {
                params,
                body: body.unwrap_or_else(|| hir.empty_body()),
                range,
                reach,
            });
        };
        for (_, class) in hir.classes() {
            for &id in hir.member_list(class.members) {
                let member = hir.member(id);
                if member.kind == MemberKind::Method {
                    declare(member.params, member.body);
                }
                for &id in hir.hook_list(member.hooks) {
                    let hook = hir.hook(id);
                    declare(hook.params, hook.body);
                }
            }
        }
        for (_, function) in hir.functions() {
            declare(function.params, function.body);
        }
        declare(IdSlice::EMPTY, hir.root_body());
        facts.index_reaches();
        for (id, body) in hir.bodies() {
            let mut one = OneBody::default();
            let mut chain = Vec::new();
            facts.statements(hir, &mut one, body.statements, &mut chain);
            Self::if_guards(hir, &mut one, body.statements);
            one.flag_guards = one
                .if_guards
                .iter()
                .copied()
                .filter(|guard| {
                    guard.positive
                        && crate::scope::Scope::flag_operand(hir, guard.condition).is_some()
                })
                .collect();
            Self::operand_guards(hir, &mut one, body.statements);
            Self::captured_by_reference(hir, &mut one, body.statements);
            crate::walk::visit_every_statement(hir, body.statements, &mut |hir, id| {
                one.statements.push(id);
                if let StmtData::Foreach {
                    subject,
                    key,
                    value,
                    ..
                } = hir.stmt(id)
                {
                    if let (ExprData::Variable { name, .. }, ExprData::Reference { .. }) =
                        (hir.expr(*subject), hir.expr(*value))
                    {
                        one.by_reference_subjects.push(name.as_str().into());
                    }
                    for target in [*key, Some(*value)].into_iter().flatten() {
                        visit_expression(hir, target, &mut |hir, expr| {
                            if let ExprData::Variable { name, .. } = hir.expr(expr) {
                                one.foreach_names.push(name.as_str().into());
                            }
                        });
                    }
                }
                if let StmtData::Annotation {
                    name, ty, range, ..
                } = hir.stmt(id)
                {
                    one.annotations.push((name.clone(), range.start(), *ty));
                }
                if let StmtData::Leave { range, .. } = hir.stmt(id) {
                    one.jumps.push(range.start());
                }
            });
            one.jumps.sort_unstable();
            one.if_guard_spans = crate::range_nest::RangeNest::of(
                one.if_guards.iter().map(|guard| Some(guard.over)),
            );
            one.operand_guard_spans = crate::range_nest::RangeNest::of(
                one.operand_guards.iter().map(|guard| Some(guard.over)),
            );
            one.statement_spans = crate::range_nest::RangeNest::of(
                one.statements.iter().map(|&id| Some(hir.stmt(id).range())),
            );
            one.foreach_names.sort_unstable();
            one.foreach_names.dedup();
            one.written_unseen.sort_unstable();
            one.written_unseen.dedup();
            one.emptied.sort_unstable();
            one.emptied.dedup();
            let emptied = std::mem::take(&mut one.emptied);
            one.handed_over.retain(|site| {
                site.root.as_ref().is_some_and(|root| {
                    emptied
                        .binary_search_by(|known| (**known).cmp(root.as_str()))
                        .is_ok()
                })
            });
            one.handed_over.shrink_to_fit();
            one.by_reference_subjects.sort_unstable();
            one.by_reference_subjects.dedup();
            one.writes_by_start = (0..one.writes.len())
                .map(|index| u32::try_from(index).expect("fewer than 4G writes in one body"))
                .collect();
            one.writes_by_start
                .sort_by_key(|&index| one.writes[index as usize].range.start());
            for (index, site) in one.writes.iter().enumerate() {
                let index = u32::try_from(index).expect("fewer than 4G writes in one body");
                match &site.root {
                    Some(root) => one
                        .in_order_by_root
                        .entry(root.as_str().into())
                        .or_default()
                        .push(index),
                    None => one.rootless.push(index),
                }
            }
            for &index in &one.writes_by_start {
                let site = &one.writes[index as usize];
                if let Some(root) = &site.root {
                    one.writes_by_root
                        .entry(root.as_str().into())
                        .or_default()
                        .push(index);
                }
            }
            facts.bodies.push((id, one));
        }
        for (index, node) in facts.nodes.iter().enumerate() {
            if let Node::Branch {
                construct,
                exclusive: true,
                ..
            } = node
            {
                facts
                    .arms_by_start
                    .entry(construct.start())
                    .or_default()
                    .push(index);
            }
        }
        facts
    }

    /// The names a closure written in these statements captures by reference *and writes*.
    ///
    /// The write is what makes the capture interesting. `$walk = function () use (&$walk) {...}` is
    /// how a closure calls itself and only *reads* the name, so the assignment beside it is still
    /// the whole answer; `$found = NULL; ... use (&$found) { $found = $row; }` writes it, and then
    /// what the visible assignments say is not what the name holds.
    ///
    /// Only a `function () use (&$x)` list: an arrow function captures by value whatever it does.
    pub(super) fn captured_by_reference(
        hir: &FileHir,
        one: &mut OneBody,
        statements: IdSlice<StmtId>,
    ) {
        let mut captured: Vec<(Name, TextRange)> = Vec::new();
        crate::walk::visit_statements(hir, statements, &mut |hir, expr| {
            let phrost_hir::body::ExprData::Closure {
                captures,
                body: inner,
                range,
                ..
            } = hir.expr(expr)
            else {
                return;
            };
            for &id in hir.expr_list(*captures) {
                let phrost_hir::body::ExprData::Reference { value, .. } = hir.expr(id) else {
                    continue;
                };
                let phrost_hir::body::ExprData::Variable { name, .. } = hir.expr(*value) else {
                    continue;
                };
                if Self::assigns(hir, hir.body(*inner).statements, name.as_str()) {
                    captured.push((name.clone(), *range));
                }
            }
        });
        if captured.is_empty() {
            return;
        }
        // Only now, since nearly every body captures nothing by reference.
        let mut loops = Vec::new();
        crate::walk::visit_every_statement(hir, statements, &mut |hir, statement| {
            if matches!(
                hir.stmt(statement),
                StmtData::Foreach { .. } | StmtData::For { .. } | StmtData::While { .. }
            ) {
                loops.push(hir.stmt(statement).range());
            }
        });
        for (name, range) in captured {
            let from = loops
                .iter()
                .filter(|around| around.contains_range(range))
                .map(|around| around.start())
                .min()
                .unwrap_or(range.start());
            one.captured_by_reference.push((name, from));
        }
    }

    /// Whether these statements assign the whole of `name`.
    ///
    /// A closure's own body, asked once per revision. `bound_by` rather than a bare match on the
    /// target, so `$found[] = $row` counts the way it does everywhere else -- it writes through the
    /// name and the caller sees the array it made.
    pub(super) fn assigns(hir: &FileHir, statements: IdSlice<StmtId>, name: &str) -> bool {
        let mut found = false;
        crate::walk::visit_statements(hir, statements, &mut |hir, expr| {
            // A compound write and a step write too: `use (&$calls) { ++$calls; }` is the commonest
            // way a test counts what a callback was handed, and left out it read the `$calls = 0`
            // before the closure as what the name still held after every call.
            let (phrost_hir::body::ExprData::Assign { target, .. }
            | phrost_hir::body::ExprData::CompoundAssign { target, .. }) = hir.expr(expr)
            else {
                return;
            };
            if crate::binding::bound_by(hir, *target)
                .is_some_and(|bound| bound.name().as_str() == name)
            {
                found = true;
            }
        });
        found
    }

    /// Whether a closure in `body` took this name by reference, so something outside the visible
    /// writes may have written it by `offset`.
    ///
    /// Not above the closure: `$parts = explode('.', $path); $copy = [...$parts]; $walk = function
    /// () use (&$parts) { ... };` reads the `explode` on the second line, since no closure exists
    /// yet to have written anything. Reading every write as unseen there gave the second line the
    /// parameter's `string` and reported unpacking it -- Laravel's `hasNested` is that method.
    pub(crate) fn captured_by_reference_in(
        &self,
        body: BodyId,
        name: &str,
        offset: TextSize,
    ) -> bool {
        self.body(body).is_some_and(|facts| {
            facts
                .captured_by_reference
                .iter()
                .any(|(captured, from)| captured.as_str() == name && *from < offset)
        })
    }

    pub(super) fn push(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// One arm of the `match` in `reach::reaching_statements` per statement kind.
    pub(super) fn statements(
        &mut self,
        hir: &FileHir,
        one: &mut OneBody,
        statements: IdSlice<StmtId>,
        chain: &mut Vec<usize>,
    ) {
        for &id in hir.stmt_list(statements) {
            let data = hir.stmt(id);
            let construct = data.range();
            let from = construct.start();
            match data {
                StmtData::Expr { expr, .. } => self.expression(hir, one, *expr, chain),
                StmtData::Return { value, .. } => {
                    if let Some(value) = value {
                        self.expression(hir, one, *value, chain);
                    }
                }
                StmtData::If {
                    condition,
                    then_branch,
                    else_branch,
                    ..
                } => {
                    self.expression(hir, one, *condition, chain);
                    for branch in [then_branch, else_branch] {
                        let Some(range) = branch_range(hir, *branch) else {
                            continue;
                        };
                        let node = self.push(Node::Branch {
                            range,
                            construct,
                            exclusive: true,
                            leaves: Leaving::of(hir, *branch, false),
                            escapes: Leaving::of(hir, *branch, true),
                            stops: Leaving::counting(hir, *branch, STOPS),
                            // An `if` arm runs once; only a loop body comes round again.
                            repeats: false,
                            again: None,
                            runs_first: None,
                        });
                        self.branch(hir, one, *branch, chain, node);
                    }
                }
                StmtData::Foreach {
                    subject,
                    key,
                    value,
                    body,
                    ..
                } => {
                    self.expression(hir, one, *subject, chain);
                    let header = self.push(Node::HeaderOf {
                        body: branch_range(hir, *body),
                        from,
                    });
                    chain.push(header);
                    if let Some(key) = key {
                        self.expression(hir, one, *key, chain);
                    }
                    self.expression(hir, one, *value, chain);
                    chain.pop();
                    // The subject is read once, and the targets are written rather than read.
                    self.shared_branch(
                        hir,
                        one,
                        *body,
                        construct,
                        chain,
                        Pass::Repeats { again: None },
                    );
                }
                StmtData::While {
                    condition,
                    body,
                    tested_first,
                    ..
                } => {
                    self.expression(hir, one, *condition, chain);
                    if !tested_first && let Some(range) = branch_range(hir, *body) {
                        self.tested_last.push((
                            hir.expr(*condition).range(),
                            range,
                            construct.start(),
                            *condition,
                        ));
                    }
                    let again = Some(hir.expr(*condition).range());
                    let pass = match tested_first {
                        true => Pass::Repeats { again },
                        false => Pass::RunsFirst { again },
                    };
                    self.shared_branch(hir, one, *body, construct, chain, pass);
                }
                StmtData::For {
                    init,
                    conditions,
                    step,
                    body,
                    ..
                } => {
                    for &id in hir.expr_list(*init) {
                        self.expression(hir, one, id, chain);
                    }
                    let header = self.push(Node::HeaderOf {
                        body: branch_range(hir, *body),
                        from,
                    });
                    chain.push(header);
                    let mut again: Option<TextRange> = None;
                    for list in [conditions, step] {
                        for &id in hir.expr_list(*list) {
                            self.expression(hir, one, id, chain);
                            let range = hir.expr(id).range();
                            again = Some(again.map_or(range, |again| again.cover(range)));
                        }
                    }
                    chain.pop();
                    self.shared_branch(hir, one, *body, construct, chain, Pass::Repeats { again });
                }
                StmtData::Block { body, .. } => self.statements(hir, one, *body, chain),
                StmtData::Try {
                    body,
                    catches,
                    finally,
                    ..
                } => {
                    let node = self.push(Node::TryBody { try_stmt: id, from });
                    chain.push(node);
                    self.statements(hir, one, *body, chain);
                    chain.pop();
                    for &catch in hir.catch_list(*catches) {
                        self.shared_branch(
                            hir,
                            one,
                            hir.catch(catch).body,
                            construct,
                            chain,
                            Pass::Once,
                        );
                    }
                    self.statements(hir, one, *finally, chain);
                }
                StmtData::Switch { subject, cases, .. } => {
                    self.expression(hir, one, *subject, chain);
                    let list = hir.switch_case_list(*cases);
                    let arms = list
                        .iter()
                        .map(|&case| {
                            let body = hir.switch_case(case).body;
                            Arm {
                                range: branch_range(hir, body),
                                leaves_with_break: Leaving::of(hir, body, true),
                            }
                        })
                        .collect();
                    self.switches.push((id, arms));
                    for (index, &case) in list.iter().enumerate() {
                        let case = hir.switch_case(case);
                        for &id in hir.expr_list(case.conditions) {
                            self.expression(hir, one, id, chain);
                        }
                        let Some(range) = branch_range(hir, case.body) else {
                            continue;
                        };
                        let node = self.push(Node::SwitchArm {
                            switch: id,
                            construct,
                            index,
                            range: Some(range),
                            leaves: Leaving::of(hir, case.body, false),
                        });
                        self.branch(hir, one, case.body, chain, node);
                    }
                }
                StmtData::Leave { .. } | StmtData::Annotation { .. } => {}
                StmtData::Bind { bindings, .. } => {
                    for &id in hir.expr_list(*bindings) {
                        self.expression(hir, one, id, chain);
                    }
                }
                StmtData::Unmodelled { inner, kind, .. } => {
                    for &id in hir.expr_list(*inner) {
                        self.expression(hir, one, id, chain);
                    }
                    if *kind == UnmodelledKind::Unset {
                        for &id in hir.expr_list(*inner) {
                            let ExprData::Index { .. } = hir.expr(id) else {
                                continue;
                            };
                            one.unsets.push(WriteSite {
                                expr: id,
                                range: hir.expr(id).range(),
                                root: write_root(hir, id),
                                chain: chain.clone().into_boxed_slice(),
                            });
                        }
                    }
                }
            }
        }
    }

    /// A branch that does not rule its siblings out: a loop body or a `catch`.
    pub(super) fn shared_branch(
        &mut self,
        hir: &FileHir,
        one: &mut OneBody,
        branch: IdSlice<StmtId>,
        construct: TextRange,
        chain: &mut Vec<usize>,
        pass: Pass,
    ) {
        let Some(range) = branch_range(hir, branch) else {
            return;
        };
        let (repeats, again, runs_first) = match pass {
            Pass::Once => (false, None, None),
            Pass::Repeats { again } => (true, again, None),
            Pass::RunsFirst { again } => {
                // Up to the first statement that can leave -- a `break`, a `continue`, a `return`
                // or a `throw`, at any depth: the last two do not reach a position past the loop
                // at all, and counting them only makes the claim narrower.
                let mut first = range.end();
                crate::walk::visit_every_statement(hir, branch, &mut |hir, statement| {
                    if let StmtData::Leave { range, .. } = hir.stmt(statement) {
                        first = first.min(range.start());
                    }
                });
                (true, again, Some(first))
            }
        };
        let node = self.push(Node::Branch {
            range,
            construct,
            exclusive: false,
            leaves: Leaving::of(hir, branch, false),
            escapes: Leaving::of(hir, branch, true),
            stops: Leaving::counting(hir, branch, STOPS),
            repeats,
            again,
            runs_first,
        });
        self.branch(hir, one, branch, chain, node);
    }

    pub(super) fn branch(
        &mut self,
        hir: &FileHir,
        one: &mut OneBody,
        branch: IdSlice<StmtId>,
        chain: &mut Vec<usize>,
        node: usize,
    ) {
        chain.push(node);
        self.statements(hir, one, branch, chain);
        chain.pop();
    }
}
