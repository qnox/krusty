//! Whether a `while (true)` loop can be left by a `break`.
//!
//! An inline-return frame is a labelled single-iteration `while (true)` loop whose exit is a
//! `break` (see `crate::fir_lower::inline_returns`). When every path through the inlined body
//! diverges before reaching an exit (`error(...)`, whose body returns a `throw`), the frame never
//! completes, which a target needs to know to leave the frame's value position unreachable.

use super::{for_each_child, ExprId, IrConst, IrExpr, IrFile};
use std::cell::RefCell;
use std::collections::HashMap;

/// The `break`s one evaluation of an expression can reach: an unlabelled one, and the labelled
/// ones by label.
#[derive(Clone, Default)]
pub(super) struct Exits<'a> {
    unlabeled: bool,
    labels: Vec<&'a str>,
}

impl<'a> Exits<'a> {
    fn merge(&mut self, other: Exits<'a>) {
        self.unlabeled |= other.unlabeled;
        for label in other.labels {
            if !self.labels.contains(&label) {
                self.labels.push(label);
            }
        }
    }

    /// Whether a `break` of the loop labelled `label` is among them.
    fn leaves(&self, label: Option<&str>) -> bool {
        self.unlabeled || label.is_some_and(|label| self.labels.contains(&label))
    }
}

/// The exits of every expression one query has walked. A query reads one immutable file, so a
/// result cannot go stale; each expression is walked once, however deeply loops nest.
pub(super) type LoopExitsWalked<'a> = RefCell<HashMap<ExprId, Exits<'a>>>;

impl IrFile {
    /// Whether `expression` is a `while (true)` loop that no reachable `break` leaves, so that
    /// evaluating it never completes normally.
    pub fn loop_never_exits(&self, expression: ExprId) -> bool {
        self.never_exits(expression, &LoopExitsWalked::default())
    }

    pub(super) fn never_exits<'a>(
        &'a self,
        expression: ExprId,
        walked: &LoopExitsWalked<'a>,
    ) -> bool {
        let IrExpr::While {
            cond,
            body,
            update,
            label,
            ..
        } = self.expr(expression)
        else {
            return false;
        };
        // A counted loop whose counter can overflow leaves from its update, the guard that
        // breaks once the counter reaches the last value.
        matches!(self.expr(*cond), IrExpr::Const(IrConst::Boolean(true)))
            && !self.exits(*body, walked).leaves(label.as_deref())
            && !update.is_some_and(|update| self.exits(update, walked).leaves(label.as_deref()))
    }

    /// The `break`s evaluating `expression` can reach. A statement after one that always diverges
    /// is never reached, and an unlabelled `break` inside a nested loop leaves that loop.
    fn exits<'a>(&'a self, expression: ExprId, walked: &LoopExitsWalked<'a>) -> Exits<'a> {
        if let Some(known) = walked.borrow().get(&expression) {
            return known.clone();
        }
        let mut reached = Exits::default();
        match self.expr(expression) {
            IrExpr::Break { label: None, .. } => reached.unlabeled = true,
            IrExpr::Break {
                label: Some(target),
                ..
            } => reached.labels.push(target.as_str()),
            IrExpr::Block { stmts, value } => {
                let mut diverged = false;
                for &statement in stmts {
                    reached.merge(self.exits(statement, walked));
                    if self.diverges_walk(
                        statement,
                        true,
                        &|_| true,
                        &|leaf, _| self.never_exits(leaf, walked),
                        walked,
                    ) {
                        diverged = true;
                        break;
                    }
                }
                if let Some(value) = value.filter(|_| !diverged) {
                    reached.merge(self.exits(value, walked));
                }
            }
            IrExpr::While { .. } => {
                for_each_child(&self.exprs, expression, &mut |child| {
                    reached.merge(self.exits(child, walked));
                });
                reached.unlabeled = false;
            }
            _ => for_each_child(&self.exprs, expression, &mut |child| {
                reached.merge(self.exits(child, walked));
            }),
        }
        walked.borrow_mut().insert(expression, reached.clone());
        reached
    }
}

#[cfg(test)]
mod tests {
    use crate::ir::{IrConst, IrExpr, IrFile};

    fn frame(ir: &mut IrFile, body: Vec<u32>) -> u32 {
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: body,
            value: None,
        });
        ir.add_expr(IrExpr::While {
            cond,
            body,
            update: None,
            post_test: false,
            label: Some("frame".to_string()),
            inline_return_frame: false,
        })
    }

    fn exit(ir: &mut IrFile, label: Option<&str>) -> u32 {
        ir.add_expr(IrExpr::Break {
            label: label.map(str::to_string),
            inline_return: false,
        })
    }

    #[test]
    fn a_frame_whose_exit_follows_a_throw_never_exits() {
        let mut ir = IrFile::default();
        let operand = ir.add_expr(IrExpr::Const(IrConst::Null));
        let thrown = ir.add_expr(IrExpr::Throw { operand });
        let exit = exit(&mut ir, Some("frame"));
        let frame = frame(&mut ir, vec![thrown, exit]);
        assert!(ir.loop_never_exits(frame));
        let outer = ir.add_expr(IrExpr::Block {
            stmts: vec![frame],
            value: None,
        });
        assert!(ir.expr_diverges_by(outer, &|leaf, _| ir.loop_never_exits(leaf)));
    }

    #[test]
    fn endless_loops_nested_deeply_are_decided_in_linear_time() {
        let mut ir = IrFile::default();
        let mut nested = frame(&mut ir, Vec::new());
        for _ in 0..2000 {
            nested = frame(&mut ir, vec![nested]);
        }
        assert!(ir.loop_never_exits(nested));
    }

    #[test]
    fn a_frame_whose_exit_follows_a_loop_that_never_exits_never_exits() {
        let mut ir = IrFile::default();
        // The frame's body is `while (true) { }` and then the frame's own exit.
        let inner = frame(&mut ir, Vec::new());
        let exit = exit(&mut ir, Some("frame"));
        let outer = frame(&mut ir, vec![inner, exit]);
        assert!(ir.loop_never_exits(inner));
        assert!(ir.loop_never_exits(outer));
    }

    #[test]
    fn a_break_in_the_update_leaves_the_loop() {
        let mut ir = IrFile::default();
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: None,
        });
        let leave = exit(&mut ir, Some("counted"));
        let update = ir.add_expr(IrExpr::Block {
            stmts: vec![leave],
            value: None,
        });
        let counted = ir.add_expr(IrExpr::While {
            cond,
            body,
            update: Some(update),
            post_test: true,
            label: Some("counted".to_string()),
            inline_return_frame: false,
        });
        assert!(!ir.loop_never_exits(counted));
    }

    #[test]
    fn a_reachable_break_leaves_the_frame() {
        let mut ir = IrFile::default();
        let labelled = exit(&mut ir, Some("frame"));
        assert!(!{
            let frame = frame(&mut ir, vec![labelled]);
            ir.loop_never_exits(frame)
        });
        let unlabeled = exit(&mut ir, None);
        let frame = frame(&mut ir, vec![unlabeled]);
        assert!(!ir.loop_never_exits(frame));
    }

    #[test]
    fn a_nested_loop_owns_its_unlabeled_break_but_not_the_frame_label() {
        let mut ir = IrFile::default();
        let inner_exit = exit(&mut ir, None);
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        let inner = ir.add_expr(IrExpr::While {
            cond,
            body: inner_exit,
            update: None,
            post_test: false,
            label: None,
            inline_return_frame: false,
        });
        let operand = ir.add_expr(IrExpr::Const(IrConst::Null));
        let thrown = ir.add_expr(IrExpr::Throw { operand });
        let frame_exit = exit(&mut ir, Some("frame"));
        let closed = frame(&mut ir, vec![inner, thrown, frame_exit]);
        assert!(ir.loop_never_exits(closed));

        let labelled = exit(&mut ir, Some("frame"));
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        let escaping = ir.add_expr(IrExpr::While {
            cond,
            body: labelled,
            update: None,
            post_test: false,
            label: None,
            inline_return_frame: false,
        });
        let open = frame(&mut ir, vec![escaping]);
        assert!(!ir.loop_never_exits(open));
    }

    #[test]
    fn only_a_constant_true_condition_loops_forever() {
        let mut ir = IrFile::default();
        let operand = ir.add_expr(IrExpr::Const(IrConst::Null));
        let thrown = ir.add_expr(IrExpr::Throw { operand });
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![thrown],
            value: None,
        });
        let conditional = ir.add_expr(IrExpr::While {
            cond,
            body,
            update: None,
            post_test: false,
            label: None,
            inline_return_frame: false,
        });
        assert!(!ir.loop_never_exits(conditional));
    }
}
