//! Where kotlinc's IR places each call of a body's syntax: a call through a receiver (`a.f(x)`)
//! starts at its callee's name, since the receiver is an element of its own; any other call keeps
//! the span of its syntax. So does a property read through a receiver (`a.p`), the call of its getter, and a write to
//! one (`a.p = v`), the call of its setter.

use super::updates::{Update, Written};
use crate::ast::{BinOp, Expr, ExprId, File, Stmt};
use crate::diag::Span;
use crate::fx_hash::{HashMap, HashSet};
use krusty_plugin_api::ir::UpdateOrigin;

pub(super) struct CallSpans {
    /// The IR span of each call by the span of its syntax, `None` where two calls share that span.
    spans: HashMap<Span, Option<Span>>,
    /// The span of the receiver written before the name of a call, read or write, by the span of
    /// its syntax.
    receivers: HashMap<Span, Option<Span>>,
    /// Expression spans extended with outer parentheses written around their direct operands, keyed
    /// by raw AST syntax span (`None` where two expressions share that raw span with differing
    /// extensions).
    expanded: HashMap<Span, Option<Span>>,
    /// Per-`ExprId` outermost span including the expression's own surrounding parentheses.
    outer_spans: Vec<Option<Span>>,
    /// The `catch` keyword span for each `catch` clause indexed by its parameter span.
    catch_keywords: HashMap<Span, Option<Span>>,
    /// Source spans of explicit `this` references (`Expr::Name("this")`).
    explicit_this: HashSet<Span>,
    /// Source spans of the negations `!in` wrote.
    negated_memberships: HashSet<Span>,
    /// The span of the `a..b` written inside each `x in a..b`.
    membership_ranges: HashMap<Span, Option<Span>>,
    /// The label each labeled loop wrote, by the span of its statement.
    loop_labels: HashMap<Span, String>,
    /// Each `++`, `--` and augmented assignment of a name, by the span of its syntax.
    updates: HashMap<Span, Update>,
}

impl CallSpans {
    pub(super) fn new(file: &File) -> Self {
        let mut spans = HashMap::default();
        let mut receivers = HashMap::default();
        let mut expanded = HashMap::default();
        let (effective_spans, outer_spans) = compute_expression_spans(file);
        let mut catch_keywords = HashMap::default();
        let mut explicit_this = HashSet::default();
        let mut negated_memberships = HashSet::default();
        let mut membership_ranges = HashMap::default();
        let loop_labels = loop_labels(file);
        let updates = updates(file, &outer_spans);
        for (id, expr) in file.expr_arena.iter().enumerate() {
            let expr_id = ExprId(id as u32);
            if let Expr::Try { catches, .. } = expr {
                for clause in catches {
                    catch_keywords
                        .entry(clause.param_span)
                        .and_modify(|known: &mut Option<Span>| {
                            if *known != Some(clause.keyword_span) {
                                *known = None;
                            }
                        })
                        .or_insert(Some(clause.keyword_span));
                }
            }
            let Some(span) = file.expr_span(expr_id) else {
                continue;
            };
            // The parser marks both the `contains` call and the negation of one `!in` with
            // that operator's token.
            if let Expr::Unary { operand, .. } = expr {
                let token = file.operator_token_spans.get(&(id as u32));
                if token.is_some() && token == file.operator_token_spans.get(&operand.0) {
                    negated_memberships.insert(span);
                }
            }
            if let Expr::InRange { start, end, .. } = expr {
                let start = outer_spans[start.0 as usize];
                let end = outer_spans[end.0 as usize];
                if let (Some(start), Some(end)) = (start, end) {
                    record_span(&mut membership_ranges, span, Span::new(start.lo, end.hi));
                }
            }
            let effective = effective_spans[id].unwrap_or(span);
            if effective != span {
                record_span(&mut expanded, span, effective);
            }
            if matches!(expr, Expr::Name(name) if name == "this") {
                explicit_this.insert(span);
            }
            let receiver = match expr {
                Expr::Call { callee, .. } => match file.expr(*callee) {
                    Expr::Member { receiver, .. } => Some(*receiver),
                    _ => None,
                },
                Expr::Member { receiver, .. } => Some(*receiver),
                _ => None,
            };
            if let Some(receiver) = receiver.and_then(|id| effective_spans[id.0 as usize]) {
                record_span(&mut receivers, span, receiver);
            }
            let ir = match expr {
                Expr::Call { callee, .. } => {
                    if file.infix_calls.contains(&expr_id.0) {
                        effective
                    } else if let Expr::Member { name, .. } = file.expr(*callee) {
                        Span::new(file.member_name_span(*callee, name).lo, effective.hi)
                    } else {
                        effective
                    }
                }
                // A property read through a receiver is the call of its getter at the property's name.
                Expr::Member { name, .. } => {
                    Span::new(file.member_name_span(expr_id, name).lo, effective.hi)
                }
                // An unqualified property read is the call of its getter over the name itself.
                Expr::Name(_) => effective,
                _ => continue,
            };
            record_span(&mut spans, span, ir);
        }
        for (id, stmt) in file.stmt_arena.iter().enumerate() {
            let Stmt::AssignMember { receiver, .. } = stmt else {
                continue;
            };
            let (Some(&span), Some(name)) = (
                file.stmt_spans.get(id),
                file.assignment_member_name_spans.get(&(id as u32)),
            ) else {
                continue;
            };
            if let Some(receiver) = effective_spans[receiver.0 as usize] {
                record_span(&mut receivers, span, receiver);
            }
            let ir = Span::new(name.lo, span.hi);
            record_span(&mut spans, span, ir);
        }
        // An operator an update selected is a call nothing writes as one.
        for (&span, update) in &updates {
            if update.is_increment() {
                spans.insert(span, Some(update.operator_span(span)));
            } else {
                spans.insert(span, Some(span));
            }
        }
        for (id, stmt) in file.stmt_arena.iter().enumerate() {
            let (Stmt::Assign { value, .. } | Stmt::AssignMember { value, .. }) = stmt else {
                continue;
            };
            let Some(&span) = file.stmt_spans.get(id) else {
                continue;
            };
            if let (true, Some(operator)) = (updates.contains_key(&span), file.expr_span(*value)) {
                spans.insert(operator, Some(span));
            }
        }
        Self {
            spans,
            receivers,
            expanded,
            outer_spans,
            updates,
            catch_keywords,
            explicit_this,
            negated_memberships,
            membership_ranges,
            loop_labels,
        }
    }

    /// The IR span of the call written at `span`, or `None` when no single call is written there.
    pub(super) fn get(&self, span: Span) -> Option<Span> {
        self.spans.get(&span).copied().flatten()
    }

    /// The span of the receiver written in the call, read or write at `span`.
    pub(super) fn receiver(&self, span: Span) -> Option<Span> {
        self.receivers.get(&span).copied().flatten()
    }

    /// The label of the loop statement at `span`.
    pub(super) fn loop_label(&self, span: Span) -> Option<&str> {
        self.loop_labels.get(&span).map(String::as_str)
    }

    /// The span of the range written in the membership at `span`, `None` when `span` is no
    /// membership in a range literal.
    pub(super) fn membership_range(&self, span: Span) -> Option<Span> {
        self.membership_ranges.get(&span).copied().flatten()
    }

    /// `raw` extended with outer parentheses written around its edge operands, when unambiguous.
    pub(super) fn expanded_span(&self, raw: Span) -> Span {
        self.expanded.get(&raw).copied().flatten().unwrap_or(raw)
    }

    /// Outermost source span of AST expression `id`, including parentheses written directly around it.
    pub(super) fn outer_expr_span(&self, id: ExprId) -> Option<Span> {
        self.outer_spans.get(id.0 as usize).copied().flatten()
    }

    /// The `catch` keyword span for a `catch` clause with `param_span`, if unambiguous.
    pub(super) fn catch_keyword(&self, param_span: Span) -> Option<Span> {
        self.catch_keywords.get(&param_span).copied().flatten()
    }

    /// The `++`, `--` or augmented assignment written at `span`.
    pub(super) fn update(&self, span: Span) -> Option<Update> {
        self.updates.get(&span).copied()
    }

    /// Whether the negation at `span` is the one `!in` wrote.
    pub(super) fn is_negated_membership(&self, span: Span) -> bool {
        self.negated_memberships.contains(&span)
    }

    /// Whether `span` wrote an explicit `this` expression in source.
    pub(super) fn is_explicit_this(&self, span: Span) -> bool {
        self.explicit_this.contains(&span)
    }
}

fn record_span(map: &mut HashMap<Span, Option<Span>>, raw: Span, mapped: Span) {
    map.entry(raw)
        .and_modify(|known: &mut Option<Span>| {
            if *known != Some(mapped) {
                *known = None;
            }
        })
        .or_insert(Some(mapped));
}

fn edge_children(file: &File, id: ExprId) -> (Option<ExprId>, Option<ExprId>) {
    match file.expr(id) {
        Expr::Binary { lhs, rhs, .. }
        | Expr::Elvis { lhs, rhs }
        | Expr::RangeTo {
            lo: lhs, hi: rhs, ..
        } => (Some(*lhs), Some(*rhs)),
        Expr::Call { callee, args } if file.infix_calls.contains(&id.0) => {
            let left = match file.expr(*callee) {
                Expr::Member { receiver, .. } => Some(*receiver),
                _ => None,
            };
            (left, args.last().copied())
        }
        // `value in container` is `container.contains(value)`: the value is written first.
        Expr::Call { callee, args } if file.operator_token_spans.contains_key(&id.0) => {
            match file.expr(*callee) {
                Expr::Member { receiver, name } if name == "contains" => {
                    (args.first().copied(), Some(*receiver))
                }
                _ => (None, None),
            }
        }
        // The `not` that `!in` wrote shares its operator with the call, and starts where it does.
        Expr::Unary { operand, .. }
            if file.operator_token_spans.contains_key(&id.0)
                && file.operator_token_spans.get(&id.0)
                    == file.operator_token_spans.get(&operand.0) =>
        {
            (Some(*operand), Some(*operand))
        }
        // `(receiver).name(…)` starts with the receiver's parentheses.
        Expr::Call { callee, .. } => match file.expr(*callee) {
            Expr::Member { receiver, .. } => (Some(*receiver), None),
            _ => (None, None),
        },
        Expr::Unary { operand, .. } => (None, Some(*operand)),
        Expr::InRange { value, end, .. } => (Some(*value), Some(*end)),
        Expr::NotNull { operand } | Expr::Is { operand, .. } | Expr::As { operand, .. } => {
            (Some(*operand), None)
        }
        _ => (None, None),
    }
}

fn compute_expression_spans(file: &File) -> (Vec<Option<Span>>, Vec<Option<Span>>) {
    let count = file.expr_arena.len();
    let mut effective: Vec<Option<Span>> = vec![None; count];
    let mut outer: Vec<Option<Span>> = vec![None; count];
    let mut state = vec![0u8; count];
    let mut stack = Vec::new();
    for root in 0..count {
        if state[root] != 0 {
            continue;
        }
        stack.push((root, false));
        while let Some((id, ready)) = stack.pop() {
            if ready {
                if state[id] == 2 {
                    continue;
                }
                let expr_id = ExprId(id as u32);
                if let Some(mut eff) = file.expr_span(expr_id) {
                    let (left, right) = edge_children(file, expr_id);
                    // The operand of a `when (x) { is T -> }` condition is the subject, which is
                    // written before the condition and is no part of its span.
                    if let Some(left) = left
                        .and_then(|child| outer.get(child.0 as usize).copied().flatten())
                        .filter(|left| left.hi > eff.lo)
                    {
                        eff.lo = eff.lo.min(left.lo);
                    }
                    if let Some(right) =
                        right.and_then(|child| outer.get(child.0 as usize).copied().flatten())
                    {
                        eff.hi = eff.hi.max(right.hi);
                    }
                    effective[id] = Some(eff);
                    outer[id] = Some(
                        file.parenthesized_expression_spans
                            .get(&(id as u32))
                            .copied()
                            .map_or(eff, |parens| {
                                Span::new(parens.lo.min(eff.lo), parens.hi.max(eff.hi))
                            }),
                    );
                }
                state[id] = 2;
                continue;
            }
            if state[id] != 0 {
                continue;
            }
            state[id] = 1;
            stack.push((id, true));
            let (left, right) = edge_children(file, ExprId(id as u32));
            for child in [left, right].into_iter().flatten() {
                let idx = child.0 as usize;
                if idx < count && state[idx] == 0 {
                    stack.push((idx, false));
                }
            }
        }
    }
    (effective, outer)
}

fn updates(file: &File, outer_spans: &[Option<Span>]) -> HashMap<Span, Update> {
    let increment = |dec, prefix| match (dec, prefix) {
        (false, true) => UpdateOrigin::PrefixIncrement,
        (true, true) => UpdateOrigin::PrefixDecrement,
        (false, false) => UpdateOrigin::PostfixIncrement,
        (true, false) => UpdateOrigin::PostfixDecrement,
    };
    let mut updates = HashMap::default();
    for (id, expr) in file.expr_arena.iter().enumerate() {
        let Expr::IncDec {
            target,
            dec,
            prefix,
        } = expr
        else {
            continue;
        };
        let (Expr::Name(_), Some(span), Some(target)) = (
            file.expr(*target),
            file.expr_span(ExprId(id as u32)),
            file.expr_span(*target),
        ) else {
            continue;
        };
        let origin = increment(*dec, *prefix);
        let written = None;
        updates.insert(
            span,
            Update {
                origin,
                target,
                written,
            },
        );
    }
    // Where the receiver and the name of the member `read` reads stand.
    let written = |read: ExprId| {
        let Expr::Member { receiver, name } = file.expr(read) else {
            return None;
        };
        Some(Written {
            receiver: outer_spans.get(receiver.0 as usize).copied().flatten()?,
            name: file.member_name_span(read, name).lo,
        })
    };
    for (id, stmt) in file.stmt_arena.iter().enumerate() {
        let (Some(&span), Some(&(mut target))) = (
            file.stmt_spans.get(id),
            file.assignment_target_spans.get(&(id as u32)),
        ) else {
            continue;
        };
        // The operator of `target op= value`, which the parser wrote as `target = read op value`.
        let augmented = |value: &ExprId| {
            let Expr::Binary { op, lhs, .. } = file.expr(*value) else {
                return None;
            };
            if !file.compound_assignment_read_spans.contains_key(&lhs.0) {
                return None;
            }
            let origin = match op {
                BinOp::Add => UpdateOrigin::PlusAssign,
                BinOp::Sub => UpdateOrigin::MinusAssign,
                BinOp::Mul => UpdateOrigin::TimesAssign,
                BinOp::Div => UpdateOrigin::DivideAssign,
                BinOp::Rem => UpdateOrigin::RemainderAssign,
                _ => return None,
            };
            Some((origin, *lhs))
        };
        let (origin, written) = match stmt {
            Stmt::IncDec { dec, prefix, .. } => (increment(*dec, *prefix), None),
            Stmt::Assign { value, .. } => match augmented(value) {
                Some((origin, _)) => (origin, None),
                None => continue,
            },
            Stmt::AssignMember { value, .. } => {
                let Some((origin, read)) = augmented(value) else {
                    continue;
                };
                // The read it expanded to stands at the operator, and records where the name is.
                let written = written(read).and_then(|written| {
                    let name = file.compound_assignment_read_spans.get(&read.0)?.lo;
                    Some(Written { name, ..written })
                });
                // The target written is the receiver through the name.
                if let Some(written) = written {
                    target = Span::new(written.receiver.lo, target.hi);
                }
                (origin, written)
            }
            _ => continue,
        };
        updates.insert(
            span,
            Update {
                origin,
                target,
                written,
            },
        );
    }
    // `a.b++` is the block the parser expanded it into, over the statement it expanded to.
    for (&block, access) in &file.incdec_accesses {
        let (Stmt::Local { init: read, .. }, Stmt::IncDec { dec, .. }) =
            (file.stmt(access.value), file.stmt(access.update))
        else {
            continue;
        };
        let (Some(span), Some(target), Some(written)) =
            (file.expr_span(block), file.expr_span(*read), written(*read))
        else {
            continue;
        };
        updates.insert(
            span,
            Update {
                origin: increment(*dec, access.prefix),
                target,
                written: Some(written),
            },
        );
    }
    updates
}

fn loop_labels(file: &File) -> HashMap<Span, String> {
    let loops = file.stmt_arena.iter().enumerate();
    loops
        .filter_map(|(id, stmt)| {
            let (Stmt::While { label, .. } | Stmt::DoWhile { label, .. }) = stmt else {
                return None;
            };
            Some((*file.stmt_spans.get(id)?, label.clone()?))
        })
        .collect()
}
