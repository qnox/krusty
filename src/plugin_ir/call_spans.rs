//! Where kotlinc's IR places each call of a body's syntax: a call through a receiver (`a.f(x)`)
//! starts at its callee's name, since the receiver is an element of its own; any other call keeps
//! the span of its syntax. So does a property read through a receiver (`a.p`), the call of its getter, and a write to
//! one (`a.p = v`), the call of its setter.

use crate::ast::{Expr, File, Stmt};
use crate::diag::Span;
use crate::fx_hash::{HashMap, HashSet};

pub(super) struct CallSpans {
    /// The IR span of each call by the span of its syntax, `None` where two calls share that span.
    spans: HashMap<Span, Option<Span>>,
    /// The `catch` keyword span for each `catch` clause indexed by its parameter span.
    catch_keywords: HashMap<Span, Option<Span>>,
    /// Source spans of explicit `this` references (`Expr::Name("this")`).
    explicit_this: HashSet<Span>,
}

impl CallSpans {
    pub(super) fn new(file: &File) -> Self {
        let mut spans = HashMap::default();
        let mut catch_keywords = HashMap::default();
        let mut explicit_this = HashSet::default();
        for (id, expr) in file.expr_arena.iter().enumerate() {
            let expr_id = crate::ast::ExprId(id as u32);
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
            if matches!(expr, Expr::Name(name) if name == "this") {
                explicit_this.insert(span);
            }
            let ir = match expr {
                Expr::Call { callee, .. } => match file.expr(*callee) {
                    Expr::Member { name, .. } => {
                        Span::new(file.member_name_span(*callee, name).lo, span.hi)
                    }
                    _ => span,
                },
                // A property read through a receiver is the call of its getter at the property's name.
                Expr::Member { name, .. } => {
                    Span::new(file.member_name_span(expr_id, name).lo, span.hi)
                }
                // An unqualified property read is the call of its getter over the name itself.
                Expr::Name(_) => span,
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
            let Stmt::AssignMember { .. } = stmt else {
                continue;
            };
            let (Some(&span), Some(name)) = (
                file.stmt_spans.get(id),
                file.assignment_member_name_spans.get(&(id as u32)),
            ) else {
                continue;
            };
            let ir = Span::new(name.lo, span.hi);
            spans
                .entry(span)
                .and_modify(|known: &mut Option<Span>| {
                    if *known != Some(ir) {
                        *known = None;
                    }
                })
                .or_insert(Some(ir));
        }
        Self {
            spans,
            catch_keywords,
            explicit_this,
        }
    }

    /// The IR span of the call written at `span`, or `None` when no single call is written there.
    pub(super) fn get(&self, span: Span) -> Option<Span> {
        self.spans.get(&span).copied().flatten()
    }

    /// The `catch` keyword span for a `catch` clause with `param_span`, if unambiguous.
    pub(super) fn catch_keyword(&self, param_span: Span) -> Option<Span> {
        self.catch_keywords.get(&param_span).copied().flatten()
    }

    /// Whether `span` wrote an explicit `this` expression in source.
    pub(super) fn is_explicit_this(&self, span: Span) -> bool {
        self.explicit_this.contains(&span)
    }
}
