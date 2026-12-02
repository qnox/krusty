//! Where kotlinc's IR places each call of a body's syntax: a call through a receiver (`a.f(x)`)
//! starts at its callee's name, since the receiver is an element of its own; any other call keeps
//! the span of its syntax. So does a property read through a receiver (`a.p`), the call of its getter, and a write to
//! one (`a.p = v`), the call of its setter.

use crate::ast::{Expr, File, Stmt};
use crate::diag::Span;
use crate::fx_hash::HashMap;

pub(super) struct CallSpans {
    /// The IR span of each call by the span of its syntax, `None` where two calls share that span.
    spans: HashMap<Span, Option<Span>>,
}

impl CallSpans {
    pub(super) fn new(file: &File) -> Self {
        let mut spans = HashMap::default();
        for (id, expr) in file.expr_arena.iter().enumerate() {
            let Some(span) = file.expr_span(crate::ast::ExprId(id as u32)) else {
                continue;
            };
            let ir = match expr {
                Expr::Call { callee, .. } => match file.expr(*callee) {
                    Expr::Member { name, .. } => {
                        Span::new(file.member_name_span(*callee, name).lo, span.hi)
                    }
                    _ => span,
                },
                // A property read through a receiver is the call of its getter at the property's name.
                Expr::Member { name, .. } => Span::new(
                    file.member_name_span(crate::ast::ExprId(id as u32), name)
                        .lo,
                    span.hi,
                ),
                _ => continue,
            };
            spans
                .entry(span)
                .and_modify(|known: &mut Option<Span>| {
                    if *known != Some(ir) {
                        *known = None;
                    }
                })
                .or_insert(Some(ir));
        }
        for (id, stmt) in file.stmt_arena.iter().enumerate() {
            let Stmt::AssignMember { name, .. } = stmt else {
                continue;
            };
            let (Some(&span), Some(target)) = (
                file.stmt_spans.get(id),
                file.assignment_target_spans.get(&(id as u32)),
            ) else {
                continue;
            };
            let ir = Span::new(target.hi.saturating_sub(name.len() as u32), span.hi);
            spans
                .entry(span)
                .and_modify(|known: &mut Option<Span>| {
                    if *known != Some(ir) {
                        *known = None;
                    }
                })
                .or_insert(Some(ir));
        }
        Self { spans }
    }

    /// The IR span of the call written at `span`, or `None` when no single call is written there.
    pub(super) fn get(&self, span: Span) -> Option<Span> {
        self.spans.get(&span).copied().flatten()
    }
}
