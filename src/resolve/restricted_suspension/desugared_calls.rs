//! The calls a form makes without an expression of their own: the `set` of `a[i] = v`, an
//! in-place `plusAssign`, the `inc` of `a++`, a loop's iteration, a destructuring's `componentN`
//! and the two calls of `v in a..b`. kotlinc judges each against the value it saved where it saved one, which no
//! declaration introduces.

use super::super::critical_section_suspension::increment_operator_span;
use super::*;
use crate::diag::Span;

/// One call of a form: where it is reported, its receiver and its selection.
type DesugaredCall<'a> = (Span, Operand, &'a ResolvedCall);

impl Checker<'_> {
    /// The receivers of each suspend call `statement` makes itself, with where it is reported.
    pub(in crate::resolve) fn restricted_statement_uses(
        &self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
    ) -> Vec<(Span, RestrictedUse)> {
        let mut calls = Vec::new();
        self.in_place_calls(statement, &mut calls);
        match self.file.stmt(statement) {
            Stmt::IncDec { name, dec, prefix } => {
                let convention = if *dec {
                    SyntheticOperatorCall::Dec
                } else {
                    SyntheticOperatorCall::Inc
                };
                let selected = self
                    .resolved_stmt_operator_calls
                    .get(&(statement, convention));
                if let (Some(selected), Some(local)) = (selected, self.lookup(scope, name)) {
                    let span = self.stored_increment_span(statement).unwrap_or_else(|| {
                        increment_operator_span(self.file.stmt_spans[statement.0 as usize], *prefix)
                    });
                    calls.push((span, Operand::Held(local.ty), &*selected.call));
                }
            }
            Stmt::AssignIndex { array, value, .. } => {
                self.index_store_calls(statement, *array, *value, &mut calls);
            }
            Stmt::ForEach { iterable, .. } => {
                if let Some(protocol) = self.iterator_protocols.get(iterable) {
                    let span = self.span(*iterable);
                    let operand = Operand::Written(*iterable, self.expr_types[iterable.0 as usize]);
                    iteration_calls(span, operand, protocol, &mut calls);
                }
            }
            Stmt::For { range, .. } => {
                if let Some(target) = self.for_range_iterator_protocols.get(&statement) {
                    // Every call of a loop over a range is reported at the range operator.
                    let span = range.operator_span;
                    let start = range.start;
                    let operand = Operand::Written(start, self.expr_types[start.0 as usize]);
                    calls.push((span, operand, &*target.range.call));
                    let iterable = Operand::Held(target.range.call.ret());
                    iteration_calls(span, iterable, &target.protocol, &mut calls);
                }
            }
            // Each component is read from the value the declaration saved, reported at its entry.
            Stmt::Destructure { entries, init } => {
                let held = self.expr_types[init.0 as usize];
                for (index, entry) in entries.iter().enumerate() {
                    if let Some(component) = self
                        .resolved_destructure_components
                        .get(&(statement, index))
                    {
                        calls.push((entry.name_span, Operand::Held(held), &*component.call));
                    }
                }
            }
            _ => {}
        }
        self.restricted_desugared_calls(scope, calls)
    }

    /// The receivers of the `componentN` of a positional `_` entry, when it suspends. kotlinc
    /// judges it as any entry's, though the program never calls it.
    pub(in crate::resolve) fn skipped_component_uses(
        &self,
        scope: &CheckerScope<'_>,
        span: Span,
        held: Ty,
        component: &ResolvedOperatorCall,
    ) -> Vec<(Span, RestrictedUse)> {
        self.restricted_desugared_calls(scope, vec![(span, Operand::Held(held), &component.call)])
    }

    /// The receivers of each suspend call `v in a..b` makes: the range operator's on `a`, reported
    /// at that operator, and `contains` on the range it answers, reported at `in`.
    pub(in crate::resolve) fn restricted_membership_uses(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> Vec<(Span, RestrictedUse)> {
        let Expr::InRange { start, kind, .. } = self.file.expr(expression) else {
            return Vec::new();
        };
        let convention = range_operator(*kind).key;
        let Some(range) = self.resolved_operator_calls.get(&(expression, convention)) else {
            return Vec::new();
        };
        let mut calls = Vec::new();
        if let Some(&span) = self.file.operator_token_spans.get(&expression.0) {
            let operand = Operand::Written(*start, self.expr_types[start.0 as usize]);
            calls.push((span, operand, &*range.call));
        }
        let contains = self
            .resolved_operator_calls
            .get(&(expression, SyntheticOperatorCall::Contains));
        let token = self.file.membership_token_spans.get(&expression.0);
        if let (Some(contains), Some(&span)) = (contains, token) {
            calls.push((span, Operand::Held(range.call.ret()), &*contains.call));
        }
        self.restricted_desugared_calls(scope, calls)
    }

    fn restricted_desugared_calls(
        &self,
        scope: &CheckerScope<'_>,
        calls: Vec<DesugaredCall<'_>>,
    ) -> Vec<(Span, RestrictedUse)> {
        calls
            .into_iter()
            .filter_map(|(span, operand, call)| {
                let shape = self.resolved_callee_shape(None, call)?;
                let used = self.restricted_call(scope, Some(operand), None, shape);
                Some((span, used))
            })
            .collect()
    }

    /// `a op= v` through `opAssign`, reported at the operator.
    fn in_place_calls<'a>(&'a self, statement: StmtId, calls: &mut Vec<DesugaredCall<'a>>) {
        let Some(StmtLowering::PlusAssign(selected)) = self.stmt_lowers.get(&statement) else {
            return;
        };
        let (target, span) = match self.file.stmt(statement) {
            Stmt::CompoundAssign {
                target,
                operator_span,
                ..
            } => (*target, *operator_span),
            Stmt::Assign { value, .. }
            | Stmt::AssignMember { value, .. }
            | Stmt::AssignIndex { value, .. } => match self.file.expr(*value) {
                Expr::Binary {
                    lhs, operator_span, ..
                } => (*lhs, *operator_span),
                _ => return,
            },
            _ => return,
        };
        let operand = match self.file.expr(target) {
            Expr::Index { .. } => Operand::Held(self.expr_types[target.0 as usize]),
            _ => Operand::Written(target, self.expr_types[target.0 as usize]),
        };
        calls.push((span, operand, &*selected.call));
    }

    /// The `set` of `a[i] = v`, of `a[i] += v` and of `a[i]++`.
    fn index_store_calls<'a>(
        &'a self,
        statement: StmtId,
        array: ExprId,
        value: ExprId,
        calls: &mut Vec<DesugaredCall<'a>>,
    ) {
        let compound = match self.file.expr(value) {
            Expr::Binary {
                lhs, operator_span, ..
            } if self
                .file
                .compound_assignment_read_spans
                .contains_key(&lhs.0) =>
            {
                Some(*operator_span)
            }
            _ => None,
        };
        // Both `a[i] += v` and `a[i]++` save the array and indices before the `get` and `set`.
        let saved = compound.or_else(|| self.stored_increment_span(statement));
        let (span, operand) = match saved {
            Some(span) => (span, Operand::Held(self.expr_types[array.0 as usize])),
            None => (
                self.assignment_target_span(statement),
                Operand::Written(array, self.expr_types[array.0 as usize]),
            ),
        };
        for convention in [SyntheticOperatorCall::Set, SyntheticOperatorCall::Put] {
            if let Some(selected) = self
                .resolved_stmt_operator_calls
                .get(&(statement, convention))
            {
                calls.push((span, operand.clone(), &*selected.call));
            }
        }
    }

    /// The `++` or `--` of the member or indexed increment that `statement` updates or stores.
    fn stored_increment_span(&self, statement: StmtId) -> Option<Span> {
        self.file
            .incdec_accesses
            .iter()
            .find(|(_, access)| access.store == statement || access.update == statement)
            .map(|(block, access)| increment_operator_span(self.span(*block), access.prefix))
    }
}

/// A loop's `iterator()` on `iterable`, then `hasNext()` and `next()` on the iterator it holds.
fn iteration_calls<'a>(
    span: Span,
    iterable: Operand,
    protocol: &'a IteratorProtocolTarget,
    calls: &mut Vec<DesugaredCall<'a>>,
) {
    calls.push((span, iterable, &*protocol.iterator.call));
    for call in [&protocol.has_next, &protocol.next] {
        calls.push((span, Operand::Held(protocol.iter_ty), &*call.call));
    }
}
