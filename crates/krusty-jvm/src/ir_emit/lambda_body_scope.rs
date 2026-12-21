//! The outermost scope of an inline lambda's own method.
//!
//! kotlinc compiles an inline lambda to a method whose body block is the method's outermost scope:
//! its locals close at the method's end, while a nested block's locals close where that block ends.
//! A destructured parameter keeps its component rows with the parameters. A lambda that returns
//! locally is prepared as an inline-return frame around its body, so the body's block closes where
//! the returns join. Its locals still belong to the outermost scope and are held here until the
//! lambda's table is recorded.

use super::block_scope::OpenLocal;
use super::{CodeBuilder, Emitter};
use krusty::ir::{for_each_child, ExprId, IrExpr, IrFile};

/// The body block of the inline lambda whose method is being compiled, and the locals it closed.
#[derive(Default)]
pub(super) struct LambdaBodyScope {
    /// A scratch lambda method is being emitted, including templates without local returns.
    active: bool,
    /// The body's block, once the lambda's template is known to wrap it in a frame.
    root: Option<ExprId>,
    /// The block depth the body's block opened at.
    depth: Option<usize>,
    /// The safe-call guard at the end of a lambda whose result is coerced to Unit.
    unit_safe_call_tail: Option<ExprId>,
    /// The body's own locals, closed with their ranges ended, in declaration order.
    closed: Vec<OpenLocal>,
}

impl LambdaBodyScope {
    /// The scope of a lambda whose template is `template`: the body a local return frame wraps.
    pub(super) fn of_template(ir: &IrFile, template: ExprId) -> Self {
        let root = ir.inline_return_frame_body(template);
        Self {
            active: true,
            root,
            depth: None,
            unit_safe_call_tail: unit_safe_call_tail(ir, root.unwrap_or(template)),
            closed: Vec::new(),
        }
    }

    pub(super) fn discards_unit_at(&self, guard: ExprId) -> bool {
        self.unit_safe_call_tail == Some(guard)
    }

    /// The locals whose ranges closed before the lambda's table was recorded.
    pub(super) fn into_closed(self) -> Vec<OpenLocal> {
        self.closed
    }
}

fn unit_safe_call_tail(ir: &IrFile, body: ExprId) -> Option<ExprId> {
    let IrExpr::Block {
        stmts,
        value: Some(unit),
    } = ir.expr(body)
    else {
        return None;
    };
    if !matches!(ir.expr(*unit), IrExpr::UnitInstance) {
        return None;
    }
    let effect = *stmts.last()?;
    if !ir.safe_calls.contains(&effect) {
        return None;
    }
    let IrExpr::Block { value, .. } = ir.expr(effect) else {
        return None;
    };
    *value
}

impl Emitter<'_> {
    /// Note that `block` opened at the current depth, when it is the lambda body's block.
    pub(super) fn note_lambda_body_block(&mut self, block: ExprId) {
        let scope = &mut self.lambda_body_scope;
        if scope.root == Some(block) && scope.depth.is_none() {
            scope.depth = Some(self.block_depth);
        }
    }

    /// Hold a lambda body local or destructured parameter component with its original range end.
    /// Return the local to the caller for immediate recording when it belongs to another scope.
    pub(super) fn hold_lambda_body_local(
        &mut self,
        depth: usize,
        mut local: OpenLocal,
        end: u16,
    ) -> Option<OpenLocal> {
        let scope = &mut self.lambda_body_scope;
        let parameter_component =
            scope.active && local.destructured_parameter_component && local.inline_frame.is_none();
        let body_local = scope.depth == Some(depth) && local.depth == depth;
        if !body_local && !parameter_component {
            return Some(local);
        }
        local.explicit_end.get_or_insert(end);
        local.lambda_outermost = body_local;
        scope.closed.push(local);
        None
    }

    /// Record zero-length debug-local entries for named locals declared in an unreachable block
    /// tail inside an inline lambda's scratch method. `MethodInliner` runs `LocalVariablesSorter`
    /// over those entries before dead-code pruning removes empty locals, matching kotlinc's slots.
    pub(super) fn record_dead_lambda_locals(
        &self,
        tail: &[ExprId],
        value: Option<ExprId>,
        code: &mut CodeBuilder,
    ) {
        if !self.lambda_body_scope.active || !self.record_locals {
            return;
        }
        let mut cursor = self.frame.size();
        let pc = u16::try_from(code.bytes.len()).unwrap_or(u16::MAX);
        for &stmt in tail {
            self.record_dead_expr(stmt, &mut cursor, pc, code);
        }
        if let Some(value) = value {
            self.record_dead_expr(value, &mut cursor, pc, code);
        }
    }

    fn record_dead_expr(&self, expr: ExprId, cursor: &mut u16, pc: u16, code: &mut CodeBuilder) {
        match self.ir.expr(expr) {
            IrExpr::Variable {
                ty, init, named, ..
            } => {
                if let Some(init) = init {
                    self.record_dead_expr(*init, cursor, pc, code);
                }
                let slot_ty = super::local_variable_representation::slot_type(self.ir, expr, *ty);
                let slot = *cursor;
                *cursor += super::slot_words(slot_ty);
                if *named && !self.ir.call_operand_bindings.contains(&expr) {
                    if let Some(name) = crate::debug_local_names::declared_name(self.ir, expr)
                        .filter(|name| !name.is_empty() && name != "_")
                    {
                        let debug_ty =
                            super::declaration_types::void_declaration_ty(ty).unwrap_or(slot_ty);
                        let descriptor = super::declaration_types::local_variable_desc(debug_ty);
                        code.add_local_entry(pc, Some(0), slot, &name, &descriptor);
                    }
                }
            }
            IrExpr::Block { stmts, value } => {
                let mark = *cursor;
                for &stmt in stmts {
                    self.record_dead_expr(stmt, cursor, pc, code);
                }
                if let Some(value) = value {
                    self.record_dead_expr(*value, cursor, pc, code);
                }
                *cursor = mark;
            }
            IrExpr::While {
                cond,
                body,
                update,
                post_test,
                ..
            } => {
                if !*post_test {
                    self.record_dead_expr(*cond, cursor, pc, code);
                }
                let mark = *cursor;
                self.record_dead_expr(*body, cursor, pc, code);
                if let Some(update) = update {
                    self.record_dead_expr(*update, cursor, pc, code);
                }
                *cursor = mark;
                if *post_test {
                    self.record_dead_expr(*cond, cursor, pc, code);
                }
            }
            IrExpr::When { branches, .. } => {
                for (cond, branch) in branches {
                    if let Some(cond) = cond {
                        self.record_dead_expr(*cond, cursor, pc, code);
                    }
                    let mark = *cursor;
                    self.record_dead_expr(*branch, cursor, pc, code);
                    *cursor = mark;
                }
            }
            IrExpr::Try {
                body,
                catches,
                finally,
                ..
            } => {
                let mark = *cursor;
                self.record_dead_expr(*body, cursor, pc, code);
                *cursor = mark;
                for catch in catches {
                    let mark = *cursor;
                    let slot = *cursor;
                    *cursor += 1;
                    if let Some(name) = catch
                        .binding
                        .as_ref()
                        .and_then(|binding| {
                            crate::debug_local_names::catch_parameter(self.ir, binding)
                        })
                        .filter(|name| !name.is_empty() && name != "_")
                    {
                        let catch_ty = krusty::jvm::physical_type::ir_ty_to_jvm(
                            &super::stored_value_ty(catch.ty),
                        );
                        let descriptor = super::declaration_types::local_variable_desc(catch_ty);
                        code.add_local_entry(pc, Some(0), slot, &name, &descriptor);
                    }
                    self.record_dead_expr(catch.body, cursor, pc, code);
                    *cursor = mark;
                }
                if let Some(finally) = finally {
                    let mark = *cursor;
                    self.record_dead_expr(*finally, cursor, pc, code);
                    *cursor = mark;
                }
            }
            IrExpr::Lambda { .. } => {}
            _ => for_each_child(&self.ir.exprs, expr, &mut |child| {
                self.record_dead_expr(child, cursor, pc, code);
            }),
        }
    }
}

/// Record the lambda body's held `locals` through the method's end `end` unless
/// they ended earlier.
pub(super) fn record_body_locals(locals: Vec<OpenLocal>, end: u16, code: &mut CodeBuilder) {
    for local in locals {
        let length = local
            .explicit_end
            .unwrap_or(end)
            .saturating_sub(local.start);
        local.record(Some(length), code);
    }
}
