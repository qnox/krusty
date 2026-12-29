//! JVM emission for common-IR lexical blocks and their local-slot lifetimes.

use krusty::fx_hash::{HashMap, HashSet};

mod copied_frame_results;
mod inline_coercion;
mod spliced_lambda_return;

pub(super) use inline_coercion::{InlineCoercionState, InlineResultCoercionOwner};

use super::frame_map::{FrameKey, Mark, TempRole, TempSlot};
use super::local_variable_representation::is_defaulted_parameter;
use super::{CodeBuilder, Emitter, Label, Ty};
use copied_frame_results::{CopiedFrameResult, CopiedFrameTail};
use krusty::ir::{IrDebugLocalProvenance, IrExpr, IrInlineLocalRole};
use krusty::jvm::classfile::InlineLocalScope;

impl Emitter<'_> {
    /// Emit a block statement node, marking its start first when kotlinc's rule says a block of
    /// its kind marks one (an inlined call realized in place).
    pub(super) fn emit_block_node(
        &mut self,
        block: u32,
        stmts: Vec<u32>,
        value: Option<u32>,
        code: &mut CodeBuilder,
    ) {
        if crate::line_numbers::marks_line_at_start(self.ir, block) {
            self.mark_expression_start(block, code);
        }
        self.emit_statement_block(block, stmts, value, code);
    }

    /// Emit a block in statement position within its own lexical slot scope. Restoring the slot
    /// *map* afterwards keeps a local declared here out of a later merge-point frame: its slot must
    /// read as `Top` once out of scope, or a sibling branch that never initialized it fails
    /// verification. A callable's own scope leaves its debug ranges open to the callable's end, so
    /// its locals cover the return.
    pub(super) fn emit_statement_block(
        &mut self,
        block: u32,
        stmts: Vec<u32>,
        value: Option<u32>,
        code: &mut CodeBuilder,
    ) {
        self.emit_statement_block_with_tail(
            OpenBlock {
                block,
                stmts,
                value,
                materialize_tail: false,
            },
            code,
        );
    }

    /// A discarded try consumes a block's last value after the block's lexical locals close.
    pub(super) fn emit_try_statement_block(&mut self, block: u32, code: &mut CodeBuilder) -> bool {
        let IrExpr::Block {
            stmts,
            value: Some(value),
        } = self.ir.expr(block)
        else {
            return false;
        };
        let mut tail = *value;
        while let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.ir.expr(tail)
        {
            tail = *arg;
        }
        // A suspension point owns its result's discard at the resumption join.
        // A copied inline body closes its own frame around its result.
        // A safe call is a block only for its null guard: its value is the nullable result.
        if (matches!(self.ir.expr(tail), IrExpr::Block { .. })
            && !self.ir.safe_calls.contains(&tail))
            || self.machine_suspensions.contains_key(&tail)
            || self.transformed_result(tail).is_some()
            || self.is_transformed_block(block)
            || matches!(self.value_ty(*value), Ty::Unit | Ty::Nothing)
            || self.ends_in_polymorphic_call(*value)
            || self.unboxes_erased_function_result(tail)
        {
            return false;
        }
        let block = OpenBlock {
            block,
            stmts: stmts.clone(),
            value: Some(*value),
            materialize_tail: true,
        };
        self.with_copied_private_access(block.block, |emitter| {
            if crate::line_numbers::marks_line_at_start(emitter.ir, block.block) {
                emitter.mark_expression_start(block.block, code);
            }
            emitter.emit_statement_block_with_tail(block, code);
        });
        true
    }

    /// A function value's `invoke` returns an erased `Object`; kotlinc unboxes a primitive result
    /// at the call itself, so the call discards like a statement.
    fn unboxes_erased_function_result(&self, tail: u32) -> bool {
        matches!(self.ir.expr(tail), IrExpr::InvokeFunction { .. })
            && self.value_ty(tail).scalar_value_repr().is_some()
    }

    fn emit_statement_block_with_tail(&mut self, input: OpenBlock, code: &mut CodeBuilder) {
        let OpenBlock {
            block,
            ref stmts,
            value,
            ..
        } = input;
        // A `suspendCoroutineUninterceptedOrReturn` block statement is still a suspension point:
        // its result is probed and discarded the way any suspension statement's is.
        if self.is_transformed_block(block) {
            self.emit_discarding(block, code);
            return;
        }
        let inline_stack_height = code.stack_height();
        let delayed_marker = self.delayed_stack_marker(block, stmts);
        let normalizes_inline_stack = inline_stack_height != 0
            && ((self.ir.external_inline_expansions.contains(&block)
                && (delayed_marker.is_some() || self.expansion_requires_empty_stack(block)))
                || delayed_marker.is_some_and(|marker| {
                    marker == StackFrameMarker::Function || self.ir.is_inline_copy(block)
                }));
        let within_inline_lambda = normalizes_inline_stack && self.within_inline_lambda_frame();
        // A spliced lambda's marker follows evaluation of the inline call's ordinary operands.
        // Preserve the caller stack there so argument temporaries keep kotlinc's slot order. An
        // expansion without a lambda marker (for example an iteration plan) still starts at the
        // block boundary.
        let delays_stack_normalization = normalizes_inline_stack && delayed_marker.is_some();
        if normalizes_inline_stack && !delays_stack_normalization {
            open_inline_stack(code);
        }
        self.link_safe_call_chain(block, code);
        let copied_caller = self.copied_function_caller(block, code);
        let saved = self.open_slot_scope(code);
        let terminal_target = self.terminal_statement_target.take();
        let marked_initializer = self.renders_initializer_boundary(block);
        self.mark_initializer_line(block, false, code);
        let entry = InlineBodyEntry {
            normalize_at_frame: delayed_marker.filter(|_| delays_stack_normalization),
            stack_height: inline_stack_height,
            within_inline_lambda,
            opening: self.external_inline_body_opening(block, stmts),
            copied_function: copied_caller.is_some().then_some(block),
            discarded_frame_result: value
                .and_then(|value| self.discarded_copied_frame_tail(block, stmts, value)),
        };
        let brace_join_depth = self.unit_lambda_brace_depth();
        let body_stmts = stmts.clone();
        let lambda_body_frame = self
            .spliced_lambda_body_block(block, stmts, value)
            .map(|body| {
                let frame_depth = self.block_depth + 1;
                self.copied_frames
                    .body_locals
                    .push_lambda_frame(frame_depth, body);
                frame_depth
            });
        let EmittedBlock {
            discard_after_close,
            retains_postfix_temporary,
            reserved_inline_stack,
            close_lambda_before_locals,
            emit_after_frame_close,
            discard_after_frame,
            load_after_brace,
            close_discarded_provider_frame,
            discard_after_scope,
        } = self.emit_open_block_with_frame_body(input, terminal_target, entry, code);
        let mut discard_after_frame = discard_after_frame;
        // A frame that ends its loop's body is followed by the loop's back jump, not by code on the
        // resumed line, so kotlinc's `nop` for the lambda's last return is not written.
        self.operand_lines.frame_joined_only_by_jumps = code.is_dead()
            && terminal_target.is_none()
            && self.unit_lambda_brace_depth() > brace_join_depth;
        if discard_after_frame.is_some() && self.active_safe_call_selector_contains(block) {
            // The guard restores the caller's line after the copied selector discards its result.
            if let Some(words) = discard_after_frame.take() {
                discard_stack_words(words, code);
            }
        }
        let mut anchored = false;
        let mut lambda_returned = false;
        if !self.ir.callable_scopes.contains(&block) {
            self.close_external_inline_frame(block, code);
            if close_lambda_before_locals {
                self.close_spliced_lambda_frame(block, true, code);
                self.bind_unit_lambda_braces(brace_join_depth, code);
                lambda_returned = self.return_from_spliced_lambda(&body_stmts, code);
            } else if discard_after_close.is_some() && !self.ir.postfix_updates.contains(&block) {
                // A discarded `return this` (`also`/`apply`). A multi-line `}` is a `nop`
                // while the lambda locals are still open; a one-line brace shares the body's
                // line and the sweep drops the `nop`. The call-line `nop` still follows the
                // locals.
                self.emit_spliced_lambda_brace(block, code);
                self.bind_unit_lambda_braces(brace_join_depth, code);
            }
            if let Some(value) = load_after_brace {
                // After the brace join, so a labeled return discards the same `return this`
                // the fallthrough does.
                code.forget_line();
                self.mark_statement_line(value, code);
                self.emit_value(value, code);
            }
            if let Some(invocation) = close_discarded_provider_frame {
                self.close_provider_invocation_frame(invocation, code);
            }
            // A discarded copied function's return stays ahead of the pop of its result.
            if discard_after_frame.is_some() && self.opens_same_module_function_frame(block) {
                self.return_from_copied_function(value, code);
            }
            if !close_lambda_before_locals && discard_after_close.is_none() {
                lambda_returned = self.return_from_spliced_lambda(&body_stmts, code);
            }
            self.close_scope_locals(code, marked_initializer);
            if close_discarded_provider_frame.is_none() {
                anchored = self.close_copied_function_inline_frame(block, code);
            }
        }
        // A diverging body never reached the brace close above. The return still names this
        // join, so it has to be bound before any later instruction.
        if self.unit_lambda_brace_depth() > brace_join_depth {
            self.bind_unit_lambda_braces(brace_join_depth, code);
        }
        // kotlinc writes an `init` block's locals once its body ends, before the block marks its
        // closing line.
        self.mark_initializer_line(block, true, code);
        // kotlinc returns to the call's line once the inlined body ends, before the statement
        // discards its result: the `pop` occupies that line, so the cleanup drops the frame's
        // closing `nop`.
        let frame_closed_before_discard =
            discard_after_frame.is_some() && !self.ir.callable_scopes.contains(&block);
        if let Some(words) = discard_after_frame {
            if frame_closed_before_discard {
                self.close_spliced_lambda_frame_with(block, false, true, lambda_returned, code);
            }
            discard_stack_words(words, code);
        }
        if let Some(expression) = emit_after_frame_close {
            self.emit_discarding(expression, code);
        }
        if normalizes_inline_stack
            && (!delays_stack_normalization || reserved_inline_stack.is_some())
        {
            close_inline_stack(inline_stack_height, code);
        }
        // The lambda locals end at this `nop`. It returns to the inline body's line, and that
        // local-end label is what keeps it when the following instruction is the next debug point.
        // A statement `Unit` lambda already closed on its brace `nop`; the inline body's line
        // still follows its locals, where that body discards the `Unit` result. A copied body's
        // terminal `Unit` that keeps its own mapped line has already written this `nop`.
        let unit_wrote_body_line = emit_after_frame_close
            .is_some_and(|unit| self.has_retained_mapped_inline_unit_line(unit));
        if !self.ir.callable_scopes.contains(&block)
            && !unit_wrote_body_line
            && !frame_closed_before_discard
        {
            self.close_spliced_lambda_frame_with(block, false, true, lambda_returned, code);
        }
        if retains_postfix_temporary {
            // kotlinc closes the postfix block between its result load and discard. Keep that
            // ordering through the trivial-load sweep; the final nop sweep removes this anchor.
            code.nop();
        }
        if let Some(discarded) = discard_after_close {
            super::discard(self.value_ty(discarded), code);
        }
        if let Some(physical) = discard_after_scope {
            super::discard(physical, code);
        }
        if let Some(frame_depth) = lambda_body_frame {
            self.copied_frames.body_locals.pop_lambda_frame(frame_depth);
        }
        self.operand_lines.frame_joined_only_by_jumps = false;
        self.block_depth -= 1;
        self.restore_slot_scope(saved, code);
        self.release_reserved_inline_stack(reserved_inline_stack);
        // A statement-position inline expansion ran under the callee. Forget the line in effect so
        // the next mark is written even when it names that same line: a one-line `Unit` body marks
        // its closing `return` again (`markLineNumberAfterInlineIfNeeded`).
        self.mark_after_inlined_call(block, code);
        if let Some(line) = self.leave_copied_function_body(copied_caller, anchored, code) {
            code.inlined_line(line);
        }
    }

    /// Emit a block in value position: its statements run for effect and its trailing value is
    /// left on the stack. Its locals are scoped (the slot map restored) so they do not leak into an
    /// outer frame.
    pub(super) fn emit_value_block(
        &mut self,
        block: u32,
        stmts: &[u32],
        value: Option<u32>,
        code: &mut CodeBuilder,
    ) {
        if let Some(effect) = self.unit_switch_wrapper_effect(block) {
            self.emit_value(effect, code);
            return;
        }
        // External inline plans record only their semantic boundary in common IR. When evaluation
        // begins with caller operands already live, the finished-method FixStack pass derives and
        // restores their complete JVM representation from these markers.
        let inline_stack_height = code.stack_height();
        let delayed_marker = self.delayed_stack_marker(block, stmts);
        let normalizes_inline_stack = inline_stack_height != 0
            && ((self.ir.external_inline_expansions.contains(&block)
                && (delayed_marker.is_some() || self.expansion_requires_empty_stack(block)))
                || delayed_marker.is_some_and(|marker| {
                    marker == StackFrameMarker::Function || self.ir.is_inline_copy(block)
                }));
        let within_inline_lambda = normalizes_inline_stack && self.within_inline_lambda_frame();
        let delays_stack_normalization = normalizes_inline_stack && delayed_marker.is_some();
        let function_bracket =
            delays_stack_normalization && delayed_marker == Some(StackFrameMarker::Function);
        if normalizes_inline_stack && !delays_stack_normalization {
            open_inline_stack(code);
        }
        self.link_safe_call_chain(block, code);
        let copied_caller = self.copied_function_caller(block, code);
        let enclosing_operands = self.enter_external_operand_scope(block);
        self.reserve_receivers_read_twice(stmts, value);
        let enclosing_statement_line = self.statement_line;
        let saved = self.open_slot_scope(code);
        self.block_depth += 1;
        self.note_lambda_body_block(block);
        self.copied_frames
            .body_locals
            .note_lambda_body_block(block, self.block_depth);
        let lambda_body_frame = self
            .spliced_lambda_body_block(block, stmts, value)
            .map(|body| {
                self.copied_frames
                    .body_locals
                    .push_lambda_frame(self.block_depth, body);
                self.block_depth
            });
        let brace_join_depth = self.unit_lambda_brace_depth();
        let owned_unit_frames = self.unit_frames_this_lambda_closes(stmts, value);
        if !owned_unit_frames.is_empty() {
            self.open_unit_lambda_brace(owned_unit_frames);
        }
        // A same-file `Unit` lambda has no frame marker in its body. The frame block's trailing
        // `Unit` is the closing brace, and an early break must land on the instruction after it.
        // A lambda that already recorded this frame keeps that join.
        let frame_brace = self.plain_unit_return_frame(block, stmts, value);
        if let Some(frame) = frame_brace.clone() {
            self.open_unit_lambda_return_brace(vec![frame]);
        }
        let mut dead = false;
        let mut reserved_inline_stack = None;
        let mut anchored_lambda_result = false;
        let mut lambda_stack_closed = false;
        let mut deferred_invocation_result = None;
        let mut deferred_call_result_cast = None;
        let mut copied_frame_result = None;
        let mut retained_suspension = false;
        let optimized_postfix = self.emit_postfix_iinc(block, false, code);
        if !optimized_postfix {
            let mut normalize_at_frame = delayed_marker.filter(|_| delays_stack_normalization);
            let opening = self.external_inline_body_opening(block, stmts);
            let mut bound_operands = 0;
            let mut copied_frame_open = false;
            let mut lambda_frame_open = false;
            for (index, &statement) in stmts.iter().enumerate() {
                if bound_operands > 0 {
                    bound_operands -= 1;
                    continue;
                }
                self.open_external_inline_body(opening, index, statement, code);
                self.enter_copied_function_frame(
                    copied_caller.is_some().then_some(block),
                    statement,
                    &stmts[index..],
                    &mut copied_frame_open,
                    code,
                );
                self.open_parameterless_lambda(&stmts[..index], statement, code);
                // The lambda-frame line owns any caller-stack stores that FixStack inserts at the
                // opening marker. Emit the line first so those stores, not only the marker local
                // that follows them, start the mapped inline interval.
                self.mark_statement_line(statement, code);
                // An inlined lambda's body is its own codegen in kotlinc, outside the condition its
                // call stands in; the call's own mark after the body keeps the caller's state.
                if enclosing_operands.is_some()
                    && matches!(
                        self.ir.debug_local_provenance(statement),
                        Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
                    )
                {
                    self.inside_condition = false;
                    lambda_frame_open = true;
                }
                if normalize_at_frame.is_some_and(|marker| marker.opens_at(self.ir, statement)) {
                    reserved_inline_stack = Some(self.open_inline_stack_at_frame(
                        normalize_at_frame,
                        inline_stack_height,
                        within_inline_lambda,
                        code,
                    ));
                    normalize_at_frame = None;
                }
                // A statement nets zero on the operand stack (its value is stored/discarded). Reset the
                // tracked height to that baseline afterward: raw spliced control flow is opaque to the
                // builder's linear counter and can leave `cur_stack` drifted above the real,
                // verified-balanced height. Later emission still relies on accurate physical stack
                // accounting even though final-body analysis owns verifier frames.
                let base = code.stack_snapshot();
                bound_operands = self.emit_invocation_operand_bindings(&stmts[index..], code);
                if bound_operands > 0 {
                    bound_operands -= 1;
                    code.restore_stack(&base);
                    continue;
                }
                self.operand_lines.binds_external_operand = enclosing_operands.is_some()
                    && !lambda_frame_open
                    && self.feeds_lambda_receiver(&stmts[index..], value);
                if index + 1 == stmts.len()
                    && self.operand_lines.retained_suspension_tail == Some(block)
                {
                    self.operand_lines.retained_suspension_tail = None;
                    self.operand_lines.retained_suspension_result = Some(statement);
                    self.emit_value(statement, code);
                    self.operand_lines.retained_suspension_result = None;
                    self.operand_lines.binds_external_operand = false;
                    retained_suspension = !code.is_dead();
                    dead = code.is_dead();
                    break;
                }
                self.emit(statement, code);
                self.operand_lines.binds_external_operand = false;
                if self.discarding_diverges(statement) {
                    self.record_dead_lambda_locals(&stmts[index + 1..], value, code);
                    self.mark_dead_returns(&stmts[index + 1..], code);
                    dead = true;
                    break;
                }
                code.restore_stack(&base);
            }
            if !dead && !retained_suspension {
                if let Some(value) = value {
                    self.mark_statement_line(value, code);
                    if self.opens_spliced_lambda_frame(stmts) {
                        self.defer_lambda_return_to_frame_store(value);
                    }
                    // `{ effects; }` coerced to `Unit` is `Block { effects, value: UnitInstance }`.
                    // The lambda `}` stands between those effects and `Unit.INSTANCE`.
                    if self.opens_spliced_lambda_frame(stmts) {
                        if let Some((effects, unit)) = self.unit_after_lambda_effects(stmts, value)
                        {
                            for effect in effects {
                                let base = code.stack_snapshot();
                                self.emit(effect, code);
                                code.restore_stack(&base);
                            }
                            self.close_lambda_value_frame(block, code);
                            self.bind_unit_lambda_braces(brace_join_depth, code);
                            self.emit_value(unit, code);
                            if normalizes_inline_stack
                                && (!delays_stack_normalization || reserved_inline_stack.is_some())
                            {
                                self.close_or_defer_inline_stack(
                                    block,
                                    inline_stack_height,
                                    &mut reserved_inline_stack,
                                    code,
                                );
                            }
                            if let Some(frame_depth) = lambda_body_frame {
                                self.copied_frames.body_locals.pop_lambda_frame(frame_depth);
                            }
                            self.block_depth -= 1;
                            self.restore_slot_scope(saved, code);
                            self.release_reserved_inline_stack(reserved_inline_stack);
                            self.statement_line = enclosing_statement_line;
                            self.leave_external_operand_scope(enclosing_operands);
                            self.leave_copied_value_body(block, copied_caller, false, code);
                            return;
                        }
                    }
                    // `also`/`apply` end in `return this`. kotlinc closes the spliced lambda
                    // before that load, and the load itself carries the call's line. A `nop`
                    // after the load sits between the value and its consumer (`astore` of the
                    // initializer, or the join of an `if`) and is not in kotlinc's code.
                    if self.spliced_lambda_result_read(stmts, value)
                        && !self.ir.callable_scopes.contains(&block)
                    {
                        self.close_external_inline_frame(block, code);
                        // A multi-line lambda's `}` is a `nop` while its locals are still open.
                        // A one-line brace shares the body's line; the `nop` is then redundant
                        // and the trivial sweep drops it.
                        self.emit_spliced_lambda_brace(block, code);
                        self.bind_unit_lambda_braces(brace_join_depth, code);
                        self.close_scope_locals(code, false);
                        // kotlinc brackets only the lambda's body: the caller stack it saved is
                        // back before `return this` loads the result on the call's line.
                        if delays_stack_normalization
                            && reserved_inline_stack.is_some()
                            && self.inline_coercions.pending_for(block).is_none()
                        {
                            close_inline_stack(inline_stack_height, code);
                            lambda_stack_closed = true;
                        }
                        self.anchor_spliced_lambda_result(block, code);
                        self.emit_value(value, code);
                        anchored_lambda_result = true;
                    } else if self.ir.external_frame_closes.contains_key(&block) {
                        if let Some(ret) =
                            self.emit_invocation_before_result_adaptation(value, code)
                        {
                            deferred_invocation_result = Some((value, ret));
                        } else {
                            self.emit_value(value, code);
                        }
                    } else if let Some(result) =
                        self.copied_frame_result(block, value).or_else(|| {
                            // The block's lambda returns `Any?`, so kotlinc converts its result
                            // inside the lambda, before the lambda's locals end.
                            (!self.ir.is_unintercepted_suspension(block))
                                .then(|| self.spliced_lambda_result_conversion(stmts, value))
                                .flatten()
                        })
                    {
                        copied_frame_result = Some(
                            self.emit_copied_frame_result_before_adaptation(result, value, code),
                        );
                    } else if self.erased_suspension_point(value).is_some()
                        && self.erased_results.remove(&value)
                    {
                        self.emit_erased_suspension(value, code);
                    } else if let Some(cast) = (lambda_body_frame.is_none()
                        && copied_caller.is_none()
                        && !normalizes_inline_stack
                        && !self.within_inline_lambda_frame()
                        && !self.in_placed_inline_lambda()
                        && !self.opens_spliced_lambda_frame(stmts))
                    .then(|| self.call_result_cast_after_scope(block, value, code))
                    .flatten()
                    {
                        deferred_call_result_cast = Some(cast);
                    } else {
                        self.emit_spliced_lambda_value(block, stmts, value, code);
                    }
                }
            }
        }
        if !dead && !optimized_postfix && !anchored_lambda_result {
            if let Some(value) = value.filter(|_| self.opens_spliced_lambda_frame(stmts)) {
                self.mark_lambda_result_return(value, code);
            }
        }
        // A callable's own scope is its body. A value-returning lambda keeps those locals
        // open through the return, the same way a statement-position callable scope does.
        let mut anchored = false;
        let mut lambda_returned = false;
        if !anchored_lambda_result && !self.ir.callable_scopes.contains(&block) {
            self.adapt_pending_copied_result_before_lambda_close(stmts, value, code);
            self.close_external_inline_frame(block, code);
            if let Some(result) = copied_frame_result {
                self.close_provider_result_frame(result, code);
            }
            if self.opens_same_module_function_frame(block) {
                self.return_from_copied_function(value, code);
            }
            lambda_returned = self.return_from_spliced_lambda(stmts, code);
            self.close_scope_locals(code, false);
            if let Some(cast) = deferred_call_result_cast.take() {
                self.finish_result_cast(cast, code);
            }
            if function_bracket {
                // The caller's stack is back before the caller's line resumes
                // (`markLineNumberAfterInlineIfNeeded` follows `afterInlineCall`).
                if let Some(result) = copied_frame_result.take() {
                    self.adapt_copied_frame_result(result, code);
                }
                self.close_or_defer_inline_stack(
                    block,
                    inline_stack_height,
                    &mut reserved_inline_stack,
                    code,
                );
                lambda_stack_closed = true;
            }
            if !copied_frame_result.is_some_and(CopiedFrameResult::is_provider) {
                anchored = self.close_copied_function_inline_frame(block, code);
            }
        }
        if let Some(result) = copied_frame_result {
            self.adapt_copied_frame_result(result, code);
        }
        if normalizes_inline_stack
            && !lambda_stack_closed
            && (!delays_stack_normalization || reserved_inline_stack.is_some())
        {
            self.close_or_defer_inline_stack(
                block,
                inline_stack_height,
                &mut reserved_inline_stack,
                code,
            );
        }
        // After the lambda locals, including when this block is itself a callable scope and those
        // locals stay open through the return. The `nop` is the inline body's line, not the brace.
        // A `return this` already anchored that line on the load. A labeled return that has not
        // joined yet lands here, on the instruction after the brace `nop` the body already wrote.
        if self.unit_lambda_brace_depth() > brace_join_depth {
            self.bind_unit_lambda_braces(brace_join_depth, code);
        }
        if !anchored_lambda_result {
            if let Some(pending) = self
                .inline_coercions
                .pending_for(block)
                .filter(|pending| pending.defers_frame_close())
            {
                pending.closes_spliced_frame = true;
                pending.lambda_returned = lambda_returned;
            } else {
                self.close_spliced_lambda_frame_with(block, false, true, lambda_returned, code);
            }
        }
        if let Some((invocation, ret)) = deferred_invocation_result {
            self.finish_function_invocation_result(invocation, ret, code);
        }
        if let Some(frame_depth) = lambda_body_frame {
            self.copied_frames.body_locals.pop_lambda_frame(frame_depth);
        }
        self.block_depth -= 1;
        self.restore_slot_scope(saved, code);
        self.release_reserved_inline_stack(reserved_inline_stack);
        self.statement_line = enclosing_statement_line;
        self.leave_external_operand_scope(enclosing_operands);
        self.leave_copied_value_body(block, copied_caller, anchored, code);
    }

    /// kotlinc leaves a block's trailing call result as the call returned it and narrows it where
    /// the block's value is consumed, after the block's locals have ended. Emit `value` without its
    /// reference narrowing and answer the erased type on the stack and the type to narrow it to.
    fn call_result_cast_after_scope(
        &mut self,
        block: u32,
        value: u32,
        code: &mut CodeBuilder,
    ) -> Option<PendingResultCast> {
        if self.ir.callable_scopes.contains(&block)
            || self.ir.external_inline_expansions.contains(&block)
            || self.ir.is_inline_copy(block)
            || self.ir.external_frame_closes.contains_key(&block)
            || self.erased_results.contains(&value)
        {
            return None;
        }
        // A suspension point the coroutine transformer closes leaves its erased result; the
        // declared result's cast follows the block's locals, where the resumption paths join.
        if self.erased_suspension_point(value) == Some(value) {
            let result = self.transformed_result(value)?;
            if super::jvm_declared_ty(&result).is_jvm_scalar() || self.is_transformed_block(value) {
                return None;
            }
            self.emit_erased_suspension(value, code);
            return Some(PendingResultCast::Suspension(result));
        }
        let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(value).clone()
        else {
            return None;
        };
        let target = krusty::types::stored_value_ty(type_operand);
        if self.inline_coercions.is_deferred(value) || !super::ir_ty_to_jvm(&target).is_reference()
        {
            return None;
        }
        if self.erased_suspension_point(value) == Some(arg) {
            let result = self.transformed_result(arg)?;
            if super::jvm_declared_ty(&result).is_jvm_scalar()
                || super::jvm_declared_ty(&result) != super::ir_ty_to_jvm(&target)
            {
                return None;
            }
            self.emit_erased_suspension(value, code);
            return Some(PendingResultCast::Suspension(result));
        }
        if !self.is_call_result_boundary(value, arg)
            || self.diverges(arg)
            || self.transformed_result(arg).is_some()
        {
            return None;
        }
        let before = code.stack_height();
        self.emit_value(arg, code);
        // kotlinc writes the call's line again before the cast of an inlined call's result.
        let restored_line = (self.declared_block == Some(block))
            .then_some(arg)
            .filter(|arg| self.ir.inline_call_sites.contains(arg))
            .and_then(|arg| self.ir.source_line(arg))
            .map(|line| self.mapped_expression_line(arg, line));
        (code.stack_height() - before == 1)
            .then_some(PendingResultCast::Call(target, restored_line))
    }

    fn finish_result_cast(&mut self, cast: PendingResultCast, code: &mut CodeBuilder) {
        match cast {
            PendingResultCast::Call(target, restored_line) => {
                if let Some(line) = restored_line {
                    code.forget_line();
                    code.mark_line(line);
                }
                self.coerce_reference_on_stack(Ty::obj("java/lang/Object"), target, code);
            }
            PendingResultCast::Suspension(result) => {
                self.coerce_erased_suspension_result(result, code);
            }
        }
    }

    /// The active safe-call selector may retain result coercions around its copied inline body.
    /// Follow only those transparent coercions to identify that exact body.
    pub(super) fn active_safe_call_selector_contains(&self, block: u32) -> bool {
        let Some(active) = &self.active_safe_call_selector else {
            return false;
        };
        let mut selector = active.expression;
        loop {
            if selector == block {
                return true;
            }
            match self.ir.expr(selector) {
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => selector = *arg,
                _ => return false,
            }
        }
    }

    /// A copied function body can wrap the spliced lambda that produces its trailing result in
    /// transparent value blocks. The lambda frame, rather than the outer function frame, is what
    /// makes kotlinc narrow the safe-call selector before the copied frame closes.
    pub(super) fn trailing_value_opens_spliced_lambda_frame(&self, mut value: u32) -> bool {
        loop {
            let IrExpr::Block {
                stmts,
                value: Some(inner),
            } = self.ir.expr(value)
            else {
                return false;
            };
            if self.opens_spliced_lambda_frame(stmts) {
                return true;
            }
            value = *inner;
        }
    }

    fn adapt_pending_copied_result_before_lambda_close(
        &mut self,
        stmts: &[u32],
        value: Option<u32>,
        code: &mut CodeBuilder,
    ) {
        if !self.opens_spliced_lambda_frame(stmts) {
            return;
        }
        let Some(pending) = self.inline_coercions.pre_close else {
            return;
        };
        let Some(mut tail) = value else {
            return;
        };
        loop {
            if tail == pending.invocation {
                self.inline_coercions.pre_close = None;
                if !code.is_dead() {
                    self.narrow_invocation_result(pending.ret, code);
                }
                return;
            }
            match self.ir.expr(tail) {
                IrExpr::Block {
                    value: Some(inner), ..
                } => tail = *inner,
                _ => return,
            }
        }
    }

    /// The trailing value of a discarded copied result boundary. It is emitted while the copied
    /// frame is open and popped only after the frame's locals have ended.
    pub(super) fn discarded_copied_frame_result(
        &self,
        block: u32,
        stmts: &[u32],
        value: u32,
    ) -> Option<u32> {
        self.discarded_copied_frame_tail(block, stmts, value)
            .map(CopiedFrameTail::expression)
    }

    fn discarded_copied_frame_tail(
        &self,
        block: u32,
        _stmts: &[u32],
        value: u32,
    ) -> Option<CopiedFrameTail> {
        let tail = self.copied_frame_tail(block, value)?;
        let provider_owned = !tail.is_owned();
        let expression = tail.expression();
        // Select every semantic value here; emission below measures its actual JVM stack width.
        // Restricting this to calls moves a copied body's field/local/static/constructor pop back
        // inside the frame even though each of those tails physically leaves a value too. The
        // transparent carrier blocks may contain effects: emitting the complete value retains its
        // result on the stack across the enclosing copied boundary. A provider-planned invocation
        // similarly retains its own adaptation identity, but a discarded outer call suppresses
        // that consumer-only adaptation and owns the eventual pop.
        let produces_value = !matches!(
            self.value_ty(expression),
            Ty::Unit | Ty::Nothing | Ty::Error
        );
        (produces_value
            && !self.diverges(expression)
            && self.transformed_result(expression).is_none()
            && !self.machine_suspensions.contains_key(&expression)
            && (provider_owned
                || self
                    .ir
                    .invocation_result_adaptation_line(expression)
                    .is_none()))
        .then_some(tail)
    }

    /// Emit a discarded copied frame's trailing value and return the physical JVM stack width to
    /// pop after the frame ends. A function-value invocation stays erased because it has no
    /// consumer that needs its checked narrowing.
    fn emit_discarded_frame_result(
        &mut self,
        value: u32,
        result: u32,
        code: &mut CodeBuilder,
    ) -> Option<u16> {
        let erased = matches!(self.ir.expr(result), IrExpr::InvokeFunction { .. });
        if erased {
            self.erased_results.insert(result);
        }
        let before = code.stack_height();
        self.operand_lines.retained_suspension_tail = self.suspension_returned_as_unit(value);
        self.emit_value(value, code);
        self.operand_lines.retained_suspension_tail = None;
        self.erased_results.remove(&result);
        let words = code.stack_height() - before;
        (!code.is_dead() && matches!(words, 1 | 2)).then_some(words as u16)
    }

    /// The implicit `return` of an inlined lambda's trailing value. kotlinc marks a return's line
    /// once its value is on the stack, at the expression's end, and the inliner turns the return
    /// into a `nop`. The mark repeats the line in effect, so it writes nothing, unless the value
    /// ended on another line or an inline call inside it reset the line
    /// (`markLineNumberAfterInlineIfNeeded`): then the `nop` is that line's only instruction and
    /// the cleanup keeps it.
    fn mark_lambda_result_return(&mut self, value: u32, code: &mut CodeBuilder) {
        if code.is_dead() {
            return;
        }
        let Some(LambdaReturn {
            returned,
            stored_by,
        }) = self.lambda_return(value)
        else {
            return;
        };
        // A frame's store wrote its return where the early returns' exit follows it.
        if stored_by.is_some() {
            return;
        }
        self.mark_lambda_return(returned, code);
    }

    /// Write the return of a lambda whose tail is `returned`: its line, and the `nop` the
    /// inliner's `return` becomes when that line is new.
    pub(super) fn mark_lambda_return(&mut self, returned: u32, code: &mut CodeBuilder) {
        let Some(line) = self
            .ir
            .end_line(returned)
            .or_else(|| self.ir.source_line(returned))
            .filter(|line| *line != 0)
        else {
            return;
        };
        let before = code.line_marks().last().copied();
        self.mark_expression_line(returned, line, code);
        if code.line_marks().last().copied() != before {
            code.nop();
        }
    }

    /// Ask the store of a lambda body's result into its inline-return frame to write the lambda's
    /// return: the early returns leave the frame after it, as they do after kotlinc's `return`.
    fn defer_lambda_return_to_frame_store(&mut self, value: u32) {
        if let Some(LambdaReturn {
            returned,
            stored_by: Some(store),
        }) = self.lambda_return(value)
        {
            self.inline_returns.defer_lambda_return(store, returned);
        }
    }

    /// The expression a spliced lambda returns, with the frame store that carries it when the
    /// body has a labeled return.
    fn lambda_return(&self, value: u32) -> Option<LambdaReturn> {
        // The lambda body's block, and a coercion of it to the lambda's return type, carry the
        // lambda's `}`; the return is its trailing expression's. An inlined call is that
        // expression itself, not a body to look into.
        let mut returned = value;
        let mut stored_by = None;
        loop {
            returned = match *self.ir.expr(returned) {
                // A lambda the returned call runs closes its own frame, which resumes the call's
                // line before the `nop`: the body's last line is not the return's.
                IrExpr::Block { ref stmts, .. }
                    if !crate::line_numbers::realizes_inlined_call(self.ir, returned)
                        && opens_spliced_lambda_frame(self.ir, stmts) =>
                {
                    return None;
                }
                // A body with a labeled return runs in a frame that stores its result: the
                // return is the stored expression's, not the read that follows the frame.
                IrExpr::Block { ref stmts, .. } if self.stored_frame_result(stmts).is_some() => {
                    let (store, result) = self.stored_frame_result(stmts)?;
                    stored_by = Some(store);
                    result
                }
                IrExpr::Block {
                    value: Some(inner), ..
                } if !crate::line_numbers::realizes_inlined_call(self.ir, returned)
                    && !self.opens_function_frame(returned) =>
                {
                    inner
                }
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => arg,
                _ => break,
            };
        }
        Some(LambdaReturn {
            returned,
            stored_by,
        })
    }

    /// The expression a value inline-return frame stores as its result: the frame declares the
    /// result slot, then loops over `{ result = body; break }`.
    fn stored_frame_result(&self, stmts: &[u32]) -> Option<(u32, u32)> {
        let [declaration, frame_loop, ..] = stmts else {
            return None;
        };
        if !self.ir.inline_return_frames.contains_key(declaration)
            || !matches!(self.ir.expr(*declaration), IrExpr::Variable { .. })
        {
            return None;
        }
        let IrExpr::While { body, .. } = self.ir.expr(*frame_loop) else {
            return None;
        };
        let IrExpr::Block { stmts, .. } = self.ir.expr(*body) else {
            return None;
        };
        let store = *stmts.first()?;
        match self.ir.expr(store) {
            IrExpr::SetValue { value, .. } => Some((store, *value)),
            _ => None,
        }
    }

    /// Whether an inlined lambda's trailing value is a value the JVM stack carries out of the
    /// lambda frame. A `when` discards in its branches, as kotlinc's pop propagation leaves it.
    fn leaves_lambda_result(&self, value: u32) -> bool {
        !matches!(self.value_ty(value), Ty::Unit | Ty::Nothing | Ty::Error)
            && !matches!(self.ir.expr(value), IrExpr::When { .. })
            && !self.diverges(value)
            && self.transformed_result(value).is_none()
            && !self.machine_suspensions.contains_key(&value)
    }

    /// An inlined `return this` (`also`, `apply`): the block's value reads a local this block
    /// declared, and the block opened a spliced lambda frame. A read of an outer capture is the
    /// lambda's own value and stays inside the frame.
    fn spliced_lambda_result_read(&self, stmts: &[u32], value: u32) -> bool {
        let IrExpr::GetValue(slot) = self.ir.expr(value) else {
            return false;
        };
        let Some(marker_pos) = stmts.iter().position(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker { .. })
            )
        }) else {
            return false;
        };
        // Only temporaries declared ahead of the frame marker (such as `also`/`apply`'s saved
        // receiver) are outer returned receivers; body locals declared after it stay inside.
        stmts[..marker_pos].iter().any(|&statement| {
            matches!(
                self.ir.expr(statement),
                IrExpr::Variable { index, .. } if *index == *slot
            ) && !matches!(
                self.ir.debug_local_provenance(statement),
                Some(
                    krusty::ir::IrDebugLocalProvenance::InlineLambdaParameter { .. }
                        | krusty::ir::IrDebugLocalProvenance::InlineLambdaContinuation { .. }
                )
            )
        })
    }

    /// Mark a spliced lambda's `}`. A same-file copy keeps the raw line unless a containing frame
    /// maps it. A class regenerated from the inline declaration files the caller as its second
    /// source, so the brace maps with the body; a raw caller line would keep a `nop` the sweep
    /// drops when the brace and the body share a mapped line.
    fn mark_spliced_lambda_brace(&mut self, block: u32, line: u32, code: &mut CodeBuilder) {
        if self.regenerated_inline_template().is_some()
            || self
                .ir
                .inline_copy_provenance(block)
                .is_some_and(|frames| frames.len() > 1)
        {
            // The brace is the caller's lambda literal's: it maps as the lambda's body does, under
            // the caller, not under the declaration whose body the frame sits in.
            let lambda_body = match self.ir.expr(block) {
                IrExpr::Block {
                    value: Some(body), ..
                } => *body,
                _ => block,
            };
            self.mark_expression_line(lambda_body, line, code);
        } else {
            code.mark_line(line);
        }
    }

    /// The spliced lambda's closing brace, while its locals are still open.
    fn emit_spliced_lambda_brace(&mut self, block: u32, code: &mut CodeBuilder) {
        let Some(line) = self.ir.end_line(block).filter(|line| *line != 0) else {
            return;
        };
        self.mark_spliced_lambda_brace(block, line, code);
        code.nop();
    }

    /// Put the inline call's line on the instruction that follows, without a `nop`. The result
    /// load is that instruction; kotlinc's line table records the call there.
    fn anchor_spliced_lambda_result(&mut self, block: u32, code: &mut CodeBuilder) {
        let Some(line) = self.ir.source_line(block) else {
            return;
        };
        code.forget_line();
        self.mark_expression_line(block, line, code);
    }

    /// A copied inline-function expansion returns to its own line before the enclosing caller
    /// continues. The body's last instruction is on the callee's line; the caller's next
    /// instruction may be on another, so this frame's line needs an anchor of its own. A later
    /// instruction on the same line drops the `nop`.
    ///
    /// Returns whether it anchored that line.
    fn close_copied_function_inline_frame(&mut self, block: u32, code: &mut CodeBuilder) -> bool {
        if code.is_dead() || !self.closes_copied_function_frame(block) {
            return false;
        }
        let Some(line) = self.ir.source_line(block).filter(|line| *line != 0) else {
            return false;
        };
        self.mark_expression_line(block, line, code);
        code.nop();
        true
    }

    /// The block, reached from `value` through empty carrier blocks, that ends in a
    /// `suspendCoroutineUninterceptedOrReturn` block whose result its value coerces to `Unit`.
    /// kotlinc's inlined function returns that result: the frame's return comes before the pop
    /// of it, which the discarding caller emits.
    fn suspension_returned_as_unit(&self, mut value: u32) -> Option<u32> {
        loop {
            let IrExpr::Block {
                stmts,
                value: Some(inner),
            } = self.ir.expr(value)
            else {
                return None;
            };
            if let Some(&last) = stmts.last() {
                return (matches!(self.ir.expr(*inner), IrExpr::UnitInstance)
                    && self.ir.is_unintercepted_suspension(last))
                .then_some(value);
            }
            value = *inner;
        }
    }

    fn closes_copied_function_frame(&self, block: u32) -> bool {
        self.ir.inline_copy_provenance(block).is_some() && self.opens_function_frame(block)
    }

    /// kotlinc's inliner replaces a copied callee's return with `nop; goto end`
    /// (`MethodInliner.processReturns`). The return keeps its line, the returned expression's
    /// last, so a multi-line body ends on that line. The jump ends the coroutine transformer's
    /// search for the line after a suspension point (`nextDefinitelyHitLineNumber`); the optimizer
    /// then removes it.
    fn return_from_copied_function(&mut self, value: Option<u32>, code: &mut CodeBuilder) {
        // A body whose every path returns inside has no return at its end: kotlinc's inliner
        // writes the `nop; goto` at those returns, so nothing follows the last path's end.
        let returns_only = self
            .inline_returns
            .take_frame_exit_reached_by_returns_only();
        if code.is_dead() || returns_only {
            return;
        }
        // A nested copied call returns its own value: this frame's return is that call's. An
        // inlined lambda's invocation is a call of the callee's own, whose line its frame's close
        // already restored, so the return stays on it.
        let mut returned = value;
        // A `suspendCoroutineUninterceptedOrReturn` block is an inline call of its own, which
        // ends on its own last line.
        while let Some(IrExpr::Block {
            stmts,
            value: Some(inner),
        }) = returned
            .filter(|&expression| {
                !self.closes_copied_function_frame(expression)
                    && !self.ir.is_unintercepted_suspension(expression)
            })
            .map(|expression| self.ir.expr(expression))
        {
            if self.opens_spliced_lambda_frame(stmts) {
                returned = None;
                break;
            }
            // A checked coercion to `Unit` ends where the expression it coerces ends: that
            // expression is what kotlinc's inlined function returns.
            if matches!(self.ir.expr(*inner), IrExpr::UnitInstance) {
                if let Some(&coerced) = stmts.last() {
                    returned = Some(coerced);
                    break;
                }
            }
            returned = Some(*inner);
        }
        if let Some((returned, line)) = returned.and_then(|returned| {
            self.ir
                .end_line(returned)
                .or_else(|| self.ir.source_line(returned))
                .filter(|line| *line != 0)
                .map(|line| (returned, line))
        }) {
            self.mark_expression_line(returned, line, code);
        }
        code.nop();
        jump_to_next(code);
    }

    /// Whether `block`, a same-module inline function's expansion, is entered with an empty
    /// operand stack: kotlinc's `requiresEmptyStackOnEntry` holds for the callee's body when it
    /// has a try/catch, a loop, or a suspension point. The caller's operands are then saved after
    /// the call's own operands are bound, at the function-frame marker.
    fn copied_function_requires_empty_stack(&self, block: u32) -> bool {
        self.opens_same_module_function_frame(block) && self.expansion_requires_empty_stack(block)
    }

    /// Whether an inline expansion's body has a try/catch, a loop, or a suspension point: the
    /// shapes for which kotlinc brackets the call with `beforeInlineCall`/`afterInlineCall` so
    /// FixStack saves the operands the caller already pushed. A library expansion that splices a
    /// lambda is bracketed at the lambda's frame instead, whatever its own body holds.
    fn expansion_requires_empty_stack(&self, block: u32) -> bool {
        fn requires(emitter: &Emitter<'_>, e: u32) -> bool {
            if matches!(
                emitter.ir.expr(e),
                IrExpr::While { .. } | IrExpr::Try { .. }
            ) || emitter.transformed_result(e).is_some()
            {
                return true;
            }
            let mut found = false;
            krusty::ir::for_each_child(&emitter.ir.exprs, e, &mut |child| {
                found = found || requires(emitter, child);
            });
            found
        }
        requires(self, block)
    }

    /// Whether `block` is a same-module inline function's expansion.
    pub(super) fn opens_same_module_function_frame(&self, block: u32) -> bool {
        !self.ir.external_inline_expansions.contains(&block) && self.opens_function_frame(block)
    }

    /// Whether `block` opens an inline function's frame: it is that call's expansion.
    fn opens_function_frame(&self, block: u32) -> bool {
        let IrExpr::Block { stmts, .. } = self.ir.expr(block) else {
            return false;
        };
        stmts.iter().any(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(
                    IrDebugLocalProvenance::FunctionFrameMarker { .. }
                        | IrDebugLocalProvenance::AccessorFrameMarker { .. }
                )
            )
        })
    }

    /// Capture the caller state for a same-module inline function's expansion. Operand evaluation
    /// and binding still belong to the caller; [`Self::enter_copied_function_frame`] suspends the
    /// condition state only when the function-frame marker starts the copied callee body.
    fn copied_function_caller(
        &self,
        block: u32,
        code: &CodeBuilder,
    ) -> Option<CopiedFunctionCaller> {
        if self.ir.external_inline_expansions.contains(&block) || !self.opens_function_frame(block)
        {
            return None;
        }
        Some(CopiedFunctionCaller {
            line: code.current_line(),
            inside_condition: self.inside_condition,
            operand_binding: self.copied_operand_binding,
        })
    }

    /// Enter a library inline expansion. Its operand bindings are its own: the enclosing statement
    /// may be a same-module inline call's operand binding whose initializer runs this expansion,
    /// and that binding still stores without a line once the expansion returns.
    fn enter_external_operand_scope(&self, block: u32) -> Option<EnclosingOperandBinding> {
        self.ir
            .external_inline_expansions
            .contains(&block)
            .then_some(EnclosingOperandBinding(
                self.copied_operand_binding,
                self.inside_condition,
            ))
    }

    /// Leave a library inline expansion entered by [`Self::enter_external_operand_scope`],
    /// restoring the enclosing operand binding on every exit.
    fn leave_external_operand_scope(&mut self, enclosing: Option<EnclosingOperandBinding>) {
        if let Some(EnclosingOperandBinding(binding, inside_condition)) = enclosing {
            self.copied_operand_binding = binding;
            self.inside_condition = inside_condition;
        }
    }

    /// Cross from a same-module inline call's operand bindings into its copied callee body.
    ///
    /// The operands are kotlinc's `genValueAndPut`: each is stored straight into its parameter
    /// slot, with no line of its own. The call then marks its own line, after its operands
    /// (`visitCall`), and the inliner opens the body with a `nop` there. That `nop` survives where
    /// the call's line starts a debug range of its own (an operand on another line, or one that ran
    /// an inlined body), so the parameters' ranges start after it.
    fn enter_copied_function_frame(
        &mut self,
        copied_function: Option<u32>,
        statement: u32,
        following: &[u32],
        frame_open: &mut bool,
        code: &mut CodeBuilder,
    ) {
        let Some(block) = copied_function else {
            return;
        };
        // The callee's frame opens where its operands end: at an omitted parameter's default, which
        // kotlinc evaluates inside the frame, or at the marker when every parameter was supplied.
        let opens_frame = matches!(
            self.ir.debug_local_provenance(statement),
            Some(
                IrDebugLocalProvenance::FunctionFrameMarker { .. }
                    | IrDebugLocalProvenance::AccessorFrameMarker { .. }
                    | IrDebugLocalProvenance::DeadDefaultBranch
                    | IrDebugLocalProvenance::DefaultLambdaBranch
                    | IrDebugLocalProvenance::InlineValue {
                        role: IrInlineLocalRole::DefaultedValue,
                        ..
                    }
            )
        );
        if !opens_frame {
            if !*frame_open {
                self.copied_operand_binding = Some(statement);
                self.copied_frames.default_slots = self.defaulted_parameters(following);
            }
            return;
        }
        let dead_branch = matches!(
            self.ir.debug_local_provenance(statement),
            Some(IrDebugLocalProvenance::DeadDefaultBranch)
        );
        let lambda_branch = matches!(
            self.ir.debug_local_provenance(statement),
            Some(IrDebugLocalProvenance::DefaultLambdaBranch)
        );
        if *frame_open {
            if dead_branch {
                self.restate_dead_default_line(statement, code);
            }
            if lambda_branch {
                self.mark_default_lambda_branch_line(statement, code);
            }
            if is_defaulted_parameter(self.ir, statement) {
                self.mark_callee_signature_line(statement, code);
            }
            // The stub's call of the function itself returns to the signature line, where the
            // function's own frame marker stands.
            if matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::FunctionFrameMarker { .. })
            ) {
                if let Some(default) = self
                    .copied_frames
                    .open
                    .last()
                    .and_then(|frame| frame.default)
                {
                    // A default on the signature's own line leaves no line to return from.
                    let apart = self
                        .ir
                        .source_line(default)
                        .is_some_and(|line| self.callee_signature_line(default) != Some(line));
                    if apart {
                        self.mark_callee_signature_line(default, code);
                    }
                }
            }
            return;
        }
        *frame_open = true;
        self.inside_condition = false;
        if code.is_dead() {
            return;
        }
        if let Some(line) = self.ir.source_line(block).filter(|l| *l != 0) {
            self.mark_expression_line(block, line, code);
            code.nop();
            // The inlined body's first label follows the inliner's leading `nop`.
            code.mark_unnamed_label();
        }
        let default_call_line = code.current_line();
        let default = (dead_branch || lambda_branch || is_defaulted_parameter(self.ir, statement))
            .then_some(statement);
        // The stub starts on the signature line, ahead of the default it stores.
        if is_defaulted_parameter(self.ir, statement) {
            self.mark_callee_signature_line(statement, code);
        }
        if default.is_some() {
            self.reserve_defaulted_parameter_slots(following);
        }
        if dead_branch {
            self.restate_dead_default_line(statement, code);
        }
        if lambda_branch {
            self.mark_default_lambda_branch_line(statement, code);
        }
        let scopes_numbered = self.inline_scopes.map(|scopes| scopes.inlined);
        let default_body_scope = default.and_then(|_| self.reserve_default_body_scope(code));
        self.copied_frames.open.push(PendingCopiedFrame {
            block_depth: self.block_depth,
            start: u16::try_from(code.bytes.len()).ok(),
            default,
            enclosing_peak: self.frame.begin_peak(),
            scopes_numbered,
            default_body_scope,
            default_call_line,
        });
    }

    /// Mark the signature line of the inline function `statement` was copied from, mapped like
    /// the rest of the copy. kotlinc's `$default` stub stands on it wherever its own code does.
    fn mark_callee_signature_line(&mut self, statement: u32, code: &mut CodeBuilder) {
        if code.is_dead() {
            return;
        }
        if let Some(line) = self.callee_signature_line(statement) {
            self.mark_expression_line(statement, line, code);
        }
    }

    /// The source line of the signature of the innermost inline function `statement` was copied
    /// from.
    fn callee_signature_line(&self, statement: u32) -> Option<u32> {
        let function = self
            .ir
            .inline_copy_provenance(statement)
            .and_then(|frames| frames.first())
            .map(|frame| frame.function)?;
        self.ir.function_position(function).header_line()
    }

    /// The callee's line where the stub stored a default lambda that the expansion splices: the
    /// frame the callee opens starts on it, once.
    fn mark_default_lambda_branch_line(&mut self, branch: u32, code: &mut CodeBuilder) {
        if code.is_dead() {
            return;
        }
        if let Some(line) = self.ir.source_line(branch).filter(|line| *line != 0) {
            self.mark_expression_line(branch, line, code);
        }
    }

    /// The line a supplied parameter's removed default branch restated after its inline call. The
    /// stub wrote it whatever line was in effect, so it is written again even where it repeats.
    fn restate_dead_default_line(&mut self, branch: u32, code: &mut CodeBuilder) {
        if code.is_dead() {
            return;
        }
        if let Some(line) = self.ir.source_line(branch).filter(|line| *line != 0) {
            // The stub's first line precedes it where the frame opens on this branch.
            self.mark_expression_line(branch, line, code);
            code.forget_line();
            self.mark_expression_line(branch, line, code);
        }
    }

    fn leave_copied_value_body(
        &mut self,
        block: u32,
        caller: Option<CopiedFunctionCaller>,
        anchored: bool,
        code: &mut CodeBuilder,
    ) {
        self.copied_frames.caller_line = None;
        let Some(line) = self.leave_copied_function_body(caller, anchored, code) else {
            return;
        };
        // In a split-line condition the inline call can start on a different line from the
        // expression enclosing it. Resume the call itself, then let that expression mark the jump.
        let line = self
            .ir
            .source_line(block)
            .filter(|&line| line != 0)
            .map(|line| self.mapped_expression_line(block, line))
            .map(|line| u16::try_from(line).unwrap_or(u16::MAX))
            .unwrap_or(line);
        code.restore_inlined_caller_line(line);
        self.copied_frames.caller_line =
            Some(super::debug_lines::CopiedCallerLine::at(block, line, code));
    }

    /// kotlinc's `markLineNumberAfterInlineIfNeeded` after a same-module inline expansion: inside a
    /// condition the caller's line is written again for the jump that follows. Elsewhere the
    /// expansion's frame closing already places the caller's next line, and a frame that anchored
    /// its own line already restored the caller.
    fn leave_copied_function_body(
        &mut self,
        caller: Option<CopiedFunctionCaller>,
        anchored: bool,
        code: &CodeBuilder,
    ) -> Option<u16> {
        let caller = caller?;
        self.inside_condition = caller.inside_condition;
        self.copied_operand_binding = caller.operand_binding;
        if anchored || code.is_dead() || !caller.inside_condition {
            return None;
        }
        caller.line
    }

    /// kotlinc's `InlineCodegen` starts every inlined body with a `nop` on the call's line, after
    /// the call's operands and before the body's first frame marker. The redundant-`nop` sweep
    /// keeps it only when that line has no other instruction: `run { 1 }` keeps it, while
    /// `value.let { ... }` loses it to the receiver load already on that line.
    fn external_inline_body_opening(&self, block: u32, stmts: &[u32]) -> Option<InlineBodyOpening> {
        if !self.ir.external_inline_expansions.contains(&block) {
            return None;
        }
        let line = self.ir.source_line(block).filter(|line| *line != 0);
        let marker_index = stmts.iter().position(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(
                    IrDebugLocalProvenance::FunctionFrameMarker { .. }
                        | IrDebugLocalProvenance::AccessorFrameMarker { .. }
                        | IrDebugLocalProvenance::LambdaFrameMarker { .. }
                )
            )
        });
        // A body with no frame marker of its own (a function value invoked directly) still opens
        // where the call's operand stores end.
        let marker_index = marker_index.or_else(|| {
            let bound = stmts
                .iter()
                .take_while(|&&statement| self.ir.call_operand_bindings.contains(&statement))
                .count();
            (bound > 0 && bound < stmts.len()).then_some(bound)
        })?;
        let marker = self.ir.debug_local_provenance(stmts[marker_index]);
        let binds_operands = !matches!(
            marker,
            Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
        );
        let receiver_anchor = marker_index.checked_sub(1).filter(|&index| {
            let Some(IrDebugLocalProvenance::LambdaFrameMarker { implementation, .. }) = marker
            else {
                return false;
            };
            let receiver = stmts[index];
            self.ir.debug_local_provenance(receiver)
                == Some(IrDebugLocalProvenance::InlineLambdaReceiver { implementation })
                && matches!(
                    self.ir.expr(receiver),
                    IrExpr::Variable { init: Some(init), .. }
                        if matches!(self.ir.expr(*init), IrExpr::GetValue(_))
                )
        });
        Some(InlineBodyOpening {
            block,
            marker_index,
            binds_operands,
            receiver_anchor,
            line,
        })
    }

    pub(super) fn chained_inline_receiver_result_line(&self, block: u32) -> Option<u32> {
        let IrExpr::Block {
            stmts,
            value: Some(value),
        } = self.ir.expr(block)
        else {
            return None;
        };
        let opening = self.external_inline_body_opening(block, stmts)?;
        let line = opening.line?;
        (self.ir.start_line(block) != Some(line)
            && opening.receiver_anchor.is_some()
            && self.spliced_lambda_result_read(stmts, *value)
            && !self.ir.inline_result_adaptation_restores_caller(block))
        .then_some(line)
    }

    /// Whether the variable `declaration` is bound straight from a local's read.
    fn binds_local_read(&self, declaration: u32) -> bool {
        matches!(
            self.ir.expr(declaration),
            IrExpr::Variable { init: Some(init), .. } if self.plain_local_operand(*init)
        )
    }

    /// Whether the variable `declaration` is bound straight from a read of an earlier variable of
    /// `block` itself (the call's receiver operand): the read is the first instruction of its
    /// store, where the call's line starts. A local read from outside the block keeps the lines
    /// its own emission writes.
    fn reads_variable_of_block(&self, block: u32, declaration: u32) -> bool {
        let IrExpr::Block { stmts, .. } = self.ir.expr(block) else {
            return false;
        };
        let IrExpr::Variable {
            init: Some(init), ..
        } = self.ir.expr(declaration)
        else {
            return false;
        };
        let IrExpr::GetValue(read) = self.ir.expr(*init) else {
            return false;
        };
        stmts.iter().take_while(|&&statement| statement != declaration).any(|&statement| {
            matches!(self.ir.expr(statement), IrExpr::Variable { index, .. } if index == read)
        })
    }

    /// The inline callable's parameters bound before an external expansion's first frame marker hold
    /// the call's operands. kotlinc's `genValueAndPut` stores each straight into its parameter
    /// slot, with no line of its own, as a same-module call's operands are bound
    /// ([`Self::enter_copied_function_frame`]). A spliced lambda's own parameter is stored inside
    /// the body, after the opening, and keeps the call's line.
    fn open_external_inline_body(
        &mut self,
        opening: Option<InlineBodyOpening>,
        index: usize,
        statement: u32,
        code: &mut CodeBuilder,
    ) {
        let Some(opening) = opening else {
            return;
        };
        if index < opening.marker_index {
            if opening.binds_operands {
                self.copied_operand_binding = Some(statement);
            } else if matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::InlineLambdaParameter { .. })
            ) && !code.is_dead()
            {
                // The lambda's parameter takes the call's operand ahead of the frame marker, and
                // the call's line starts at that store, after the operand's own lines.
                if let Some(line) = opening.line {
                    if self.reads_variable_of_block(opening.block, statement) {
                        self.mark_expression_line(opening.block, line, code);
                        self.operand_lines.receiver_line_written = Some(statement);
                    } else if !self.binds_local_read(statement) {
                        self.operand_lines.value_class_receiver_line =
                            Some((statement, opening.block, line));
                    }
                }
            } else if self.ir.debug_local_provenance(statement).is_none()
                && self.ir.call_operand_bindings.contains(&statement)
                && !self.binds_local_read(statement)
            {
                // The call's receiver is evaluated first and stored into its parameter slot with
                // no line of its own.
                self.copied_operand_binding = Some(statement);
            } else if opening.receiver_anchor == Some(index) && !code.is_dead() {
                // In a direct lambda expansion, the receiver load starts the call's line.
                // A value class local is stored into the receiver through the box coercion the
                // inliner erases, so the line starts at that store.
                if let Some(line) = opening.line {
                    if self.receiver_stores_value_class_local(statement) {
                        self.operand_lines.value_class_receiver_line =
                            Some((statement, opening.block, line));
                    } else {
                        self.mark_expression_line(opening.block, line, code);
                    }
                }
            }
            return;
        }
        if index != opening.marker_index || code.is_dead() {
            return;
        }
        if let Some(line) = opening.line {
            self.mark_expression_line(opening.block, line, code);
            code.nop();
            // The inlined body's first label follows the inliner's leading `nop`.
            code.mark_unnamed_label();
        }
    }

    /// Whether the variable `statements` starts with holds an argument that the next variable
    /// stores straight into an inlined lambda's receiver, as `with(argument) { … }` does. kotlinc
    /// loads a plain local there with no line, and the call's line starts at that store.
    fn feeds_lambda_receiver(&self, statements: &[u32], block_value: Option<u32>) -> bool {
        let [holder, receiver, ..] = statements else {
            return false;
        };
        let IrExpr::Variable {
            index,
            init: Some(argument),
            ..
        } = self.ir.expr(*holder)
        else {
            return false;
        };
        // kotlinc marks a reference argument's load like any other value; only a primitive local
        // is loaded with no line of its own.
        let argument_ty = self
            .ir
            .logical_type(*argument)
            .map_or_else(|| self.value_ty(*argument), |ty| ty.canonical_semantic());
        if !matches!(
            argument_ty,
            Ty::Int
                | Ty::Byte
                | Ty::Short
                | Ty::Long
                | Ty::Float
                | Ty::Double
                | Ty::Boolean
                | Ty::Char
        ) {
            return false;
        }
        let IrExpr::Variable {
            init: Some(init), ..
        } = self.ir.expr(*receiver)
        else {
            return false;
        };
        // An expansion that returns the argument (`apply`) reads the holder again, which kotlinc
        // stores and loads like any other value.
        let returned = block_value.is_some_and(
            |value| matches!(self.ir.expr(value), IrExpr::GetValue(held) if held == index),
        );
        matches!(self.ir.expr(*init), IrExpr::GetValue(held) if held == index)
            && !returned
            && matches!(
                self.ir.debug_local_provenance(*receiver),
                Some(IrDebugLocalProvenance::InlineLambdaReceiver { .. })
            )
    }

    pub(super) fn opens_spliced_lambda_frame(&self, stmts: &[u32]) -> bool {
        opens_spliced_lambda_frame(self.ir, stmts)
    }

    /// The frame marker at which an inline copy's caller stack is saved, if it has one.
    fn delayed_stack_marker(&self, block: u32, stmts: &[u32]) -> Option<StackFrameMarker> {
        if self.opens_spliced_lambda_frame(stmts) {
            Some(StackFrameMarker::Lambda)
        } else if self.copied_function_requires_empty_stack(block) {
            Some(StackFrameMarker::Function)
        } else {
            None
        }
    }

    /// Effects of a `Unit` coercion, then the `Unit` value that follows the lambda's closing brace.
    fn unit_after_lambda_effects(
        &self,
        outer_stmts: &[u32],
        value: u32,
    ) -> Option<(Vec<u32>, u32)> {
        if !self.opens_spliced_lambda_frame(outer_stmts) {
            return None;
        }
        if matches!(self.ir.expr(value), IrExpr::UnitInstance) {
            return Some((Vec::new(), value));
        }
        let IrExpr::Block {
            stmts,
            value: Some(unit),
        } = self.ir.expr(value).clone()
        else {
            return None;
        };
        if !matches!(self.ir.expr(unit), IrExpr::UnitInstance)
            || self.opens_spliced_lambda_frame(&stmts)
        {
            return None;
        }
        Some((stmts, unit))
    }

    fn close_lambda_value_frame(&mut self, block: u32, code: &mut CodeBuilder) {
        if !self.ir.callable_scopes.contains(&block) {
            self.close_external_inline_frame(block, code);
            // `{ effects; }` coerced to `Unit`: the `}` is a `nop` while the lambda locals are
            // still open, and `Unit.INSTANCE` follows them.
            self.close_spliced_lambda_frame(block, true, code);
            self.close_scope_locals(code, false);
        } else {
            self.close_spliced_lambda_frame(block, true, code);
        }
    }

    /// Close the frame of an external inline declaration whose body lines map through the class's
    /// source map: the frame's closing line on a `nop`, the way kotlinc's inliner ends the inline
    /// interval. It runs before the frame's locals close so their ranges extend past the `nop`,
    /// and after the expansion's last instruction so a loop exiting the frame lands on it.
    fn close_external_inline_frame(&mut self, block: u32, code: &mut CodeBuilder) {
        let Some(frame) = self.ir.external_frame_closes.get(&block).cloned() else {
            return;
        };
        if code.is_dead() {
            return;
        }
        // The expansion ran under the dependency's own lines: reset the line in effect so the
        // closing mark is written even where it repeats the last one, as after an inlined body.
        code.forget_line();
        let line = self.map_external_frame_line(&frame);
        code.mark_line(line);
        code.nop();
    }

    /// The `Unit` inline-return frame this block itself is, when nothing else owns its brace join.
    ///
    /// The frame is `while (true) { …; break }` followed by `Unit`. The lambda method returns that
    /// `Unit`, and the inliner turns the return into the closing-brace `nop`. The join is bound
    /// after that return, so an early `break` lands past the `nop` and the trailing `break` still
    /// falls into it.
    fn plain_unit_return_frame(
        &self,
        block: u32,
        stmts: &[u32],
        value: Option<u32>,
    ) -> Option<String> {
        let value = value?;
        if !matches!(self.ir.expr(value), IrExpr::UnitInstance) || !self.lambda_body_returns() {
            return None;
        }
        if self.spliced_lambda_result_read(stmts, value)
            || self.ir.external_frame_closes.contains_key(&block)
            || self.copied_frame_result(block, value).is_some()
        {
            return None;
        }
        let frame_loop = stmts
            .iter()
            .copied()
            .rev()
            .find(|&statement| self.ir.inline_return_frames.contains_key(&statement))?;
        let IrExpr::While {
            label: Some(label), ..
        } = self.ir.expr(frame_loop)
        else {
            return None;
        };
        if self.has_inline_return_result(label) || self.has_open_unit_lambda_brace(label) {
            return None;
        }
        Some(label.clone())
    }

    /// `Unit` inline-return frames whose closing brace is this lambda's, not a nested lambda's.
    ///
    /// The frame's loop may sit in the block's value rather than its statements. A nested spliced
    /// lambda owns the frames inside it and records its own brace join.
    fn unit_frames_this_lambda_closes(&self, stmts: &[u32], value: Option<u32>) -> Vec<String> {
        if !self.opens_spliced_lambda_frame(stmts) {
            return Vec::new();
        }
        let mut frames = Vec::new();
        let mut pending = stmts.to_vec();
        if let Some(value) = value {
            pending.push(value);
        }
        let mut seen = HashSet::default();
        while let Some(expression) = pending.pop() {
            if !seen.insert(expression) {
                continue;
            }
            match self.ir.expr(expression) {
                IrExpr::While { label, .. }
                    if self.ir.inline_return_frames.contains_key(&expression) =>
                {
                    if let Some(label) = label.clone() {
                        if !frames.contains(&label) {
                            frames.push(label);
                        }
                    }
                    krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                        pending.push(child)
                    });
                }
                IrExpr::Block { stmts, .. } if self.opens_spliced_lambda_frame(stmts) => {}
                IrExpr::Lambda { captures, .. } => pending.extend(captures.iter().copied()),
                _ => krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                    pending.push(child)
                }),
            }
        }
        frames
    }

    /// Whether `roots` contain a `Unit` inline-return frame (`return@let` with nothing to store).
    fn contains_unit_inline_return(&self, roots: &[u32]) -> bool {
        let mut pending = roots.to_vec();
        let mut seen = krusty::fx_hash::HashSet::default();
        while let Some(expression) = pending.pop() {
            if !seen.insert(expression) {
                continue;
            }
            match self.ir.expr(expression) {
                IrExpr::While { .. } if self.ir.inline_return_frames.contains_key(&expression) => {
                    return true;
                }
                IrExpr::Lambda { captures, .. } => pending.extend(captures.iter().copied()),
                _ => krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                    pending.push(child)
                }),
            }
        }
        false
    }

    /// Close the frame of a lambda body spliced into an inline call.
    ///
    /// `brace` is the `{ effects; }` coercion to `Unit`: kotlinc marks the lambda literal's `}`
    /// and emits a `nop` while the lambda locals are still open, then materializes `Unit`. A brace
    /// on its own line starts a new entry; the local-end label on the following `Unit` keeps the
    /// `nop`. A one-line brace shares the body's line and the `nop` goes.
    ///
    /// Otherwise the locals have already ended. The `nop` returns to the inline body's own line
    /// at the invocation the lambda replaced. The local-end label sits on the `nop`, and the next
    /// debug point (the inline-function frame's end, or the consumer) keeps it.
    fn close_spliced_lambda_frame(&mut self, block: u32, brace: bool, code: &mut CodeBuilder) {
        self.close_spliced_lambda_frame_with(block, brace, true, false, code);
    }

    /// [`Self::close_spliced_lambda_frame`], where `marks_line` is false when the coercion of the
    /// frame's result already wrote the call's line back (see `restored_call_line`): the closing
    /// mark would repeat that entry. `returned` when [`Self::return_from_spliced_lambda`] already
    /// wrote the lambda's return.
    fn close_spliced_lambda_frame_with(
        &mut self,
        block: u32,
        brace: bool,
        marks_line: bool,
        returned: bool,
        code: &mut CodeBuilder,
    ) {
        let IrExpr::Block { stmts, .. } = self.ir.expr(block) else {
            return;
        };
        let opens_frame = stmts.iter().any(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
            )
        });
        if !opens_frame || code.is_dead() {
            return;
        }
        if brace {
            if let Some(line) = self.ir.end_line(block).filter(|line| *line != 0) {
                // The brace belongs to the lambda supplied by the inner frame's caller. It is a
                // raw source line there, but maps through the containing frame when that caller is
                // itself copied into another inline call.
                self.mark_spliced_lambda_brace(block, line, code);
            } else if let Some(line) = self.ir.source_line(block) {
                code.forget_line();
                self.mark_expression_line(block, line, code);
            }
            // The closing brace is an instruction of its own on the lambda's last line.
            code.nop();
        } else {
            // kotlinc's inliner replaces the lambda's return with `nop; goto end`
            // (`MethodInliner.processReturns`), where the line in effect resumes. The jump ends the
            // coroutine transformer's search for the line after a suspension in the body
            // (`nextDefinitelyHitLineNumber`); the optimizer then removes both.
            if !returned {
                code.nop();
                jump_to_next(code);
            }
            self.mark_frame_resumption_line(block, marks_line, code);
            if self.binds_inlined_suspend_lambda(stmts) {
                self.mark_after_inlined_suspend_lambda(block, code);
            }
            // An external declaration whose body is this call returns its result right away: the
            // inliner replaces that return the same way, keeping the `nop` on the resumed line.
            if self.ir.external_inline_expansions.contains(&block)
                && !self.ir.external_frame_closes.contains_key(&block)
            {
                code.nop();
                jump_to_next(code);
            }
            // A `nop` stays on the resumed line of a method the transformer does not take: after
            // a `Unit` lambda kotlinc's `getstatic Unit.INSTANCE; pop` leaves one where its
            // pop-backward step removes the pair, and this frame never materializes that result.
            // Where only local returns reach the join, that `nop` is the one kotlinc's inliner
            // writes for the lambda's final return: it has the resumed line to itself.
            let joined_by_jumps =
                std::mem::take(&mut self.operand_lines.frame_joined_only_by_jumps);
            if !self.transformer_owns_method() || joined_by_jumps {
                code.nop();
            }
        }
    }

    /// The spliced body ran under its own lines: kotlinc resets the line in effect after an
    /// inlined body, so the frame's closing mark is written even when it names that line.
    fn mark_frame_resumption_line(&mut self, block: u32, marks_line: bool, code: &mut CodeBuilder) {
        if let Some(line) = self.ir.source_line(block).filter(|_| marks_line) {
            code.forget_line();
            self.mark_expression_line(block, line, code);
        }
    }

    /// Emit one IR block while leaving its lexical slot scope open. The ordinary `Block` arm closes
    /// it immediately; a post-test loop closes it only after emitting the bottom condition, whose
    /// Kotlin scope includes declarations from the body.
    ///
    /// When the block opens a spliced lambda frame and its trailing value is a plain local read
    /// (an inlined callee's `return this`), the read is left on the stack and its expression is
    /// returned instead of being discarded here: the caller pops it once the frame's closing `nop`
    /// stands between the read and the `pop`. kotlinc's inliner emits that read mechanically and
    /// the padding it puts around the inline interval keeps the pair apart until after temporary
    /// elimination — the second read is what keeps the callee's receiver local alive — and the
    /// pop-backward step removes both.
    pub(super) fn emit_open_block(
        &mut self,
        OpenBlock {
            block,
            stmts,
            value,
            materialize_tail,
        }: OpenBlock,
        terminal_target: Option<Label>,
        entry: InlineBodyEntry,
        close_statement_lambda: bool,
        code: &mut CodeBuilder,
    ) -> EmittedBlock {
        self.reserve_receivers_read_twice(&stmts, value);
        let enclosing_statement_line = self.statement_line;
        self.block_depth += 1;
        self.note_lambda_body_block(block);
        self.copied_frames
            .body_locals
            .note_lambda_body_block(block, self.block_depth);
        let mut dead = false;
        let last_statement = stmts.len().checked_sub(1);
        let mut lambda_unit_after_effects = close_statement_lambda
            .then(|| value.and_then(|value| self.unit_after_lambda_effects(&stmts, value)))
            .flatten();
        let closes_lambda_before_locals = lambda_unit_after_effects.is_some();
        let opens_lambda_frame = value.is_some_and(|value| {
            matches!(self.ir.expr(value), IrExpr::GetValue(_))
                && stmts.iter().any(|&statement| {
                    matches!(
                        self.ir.debug_local_provenance(statement),
                        Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
                    )
                })
        });
        let owned_unit_frames = self.unit_frames_this_lambda_closes(&stmts, value);
        if !owned_unit_frames.is_empty() {
            // Bound after this lambda's closing-brace `nop`. An early break of a frame in
            // `owned_unit_frames` targets it; that frame's trailing break still falls into the nop.
            self.open_unit_lambda_brace(owned_unit_frames);
        }
        let InlineBodyEntry {
            mut normalize_at_frame,
            stack_height: inline_stack_height,
            within_inline_lambda,
            opening,
            copied_function,
            discarded_frame_result,
        } = entry;
        let mut reserved_inline_stack = None;
        // The trailing read is thrown away. Record it before the statements, so a break inside
        // them can see that the landing label will not consume the result.
        let discarded_result = (!opens_lambda_frame)
            .then_some(value)
            .flatten()
            .and_then(|value| match self.ir.expr(value) {
                IrExpr::GetValue(index) => Some(*index),
                _ => None,
            });
        if let Some(index) = discarded_result {
            self.discarded_inline_results.insert(index);
        }
        let enclosing_operands = self.enter_external_operand_scope(block);
        let optimized_postfix = self.emit_postfix_iinc(block, true, code);
        let mut bound_operands = 0;
        let mut copied_frame_open = false;
        let mut lambda_frame_open = false;
        let mut unit_switch_value = false;
        for (index, statement) in stmts.iter().copied().enumerate() {
            if optimized_postfix {
                break;
            }
            if bound_operands > 0 {
                bound_operands -= 1;
                continue;
            }
            self.open_external_inline_body(opening, index, statement, code);
            self.enter_copied_function_frame(
                copied_function,
                statement,
                &stmts[index..],
                &mut copied_frame_open,
                code,
            );
            self.open_parameterless_lambda(&stmts[..index], statement, code);
            // FixStack replaces the opening marker with the saved caller stack. Keep that
            // generated store inside the lambda frame's mapped line interval.
            self.mark_statement_line(statement, code);
            // A statement that states its own line before its operands (a safe call, an
            // intrinsic call) keeps that entry where an operand marks another line.
            if crate::line_numbers::marks_line_before_operands(
                self.ir,
                self.default_call_operands,
                statement,
            ) {
                self.mark_line_before_operands(statement, code);
            }
            if normalize_at_frame.is_some_and(|marker| marker.opens_at(self.ir, statement)) {
                reserved_inline_stack = Some(self.open_inline_stack_at_frame(
                    normalize_at_frame,
                    inline_stack_height,
                    within_inline_lambda,
                    code,
                ));
                normalize_at_frame = None;
            }
            let base = code.stack_snapshot();
            self.terminal_statement_target = (value.is_none() && Some(index) == last_statement)
                .then_some(terminal_target)
                .flatten();
            bound_operands = self.emit_invocation_operand_bindings(&stmts[index..], code);
            if bound_operands > 0 {
                bound_operands -= 1;
                code.restore_stack(&base);
                continue;
            }
            // A statement block's last `when` is its value: kotlinc pops a switch's joined `Unit`
            // after the block's locals end.
            if close_statement_lambda
                && value.is_none()
                && Some(index) == last_statement
                && !self.ir.callable_scopes.contains(&block)
                && self.is_unit_switch(statement)
            {
                self.emit_unit_switch_value(statement, code);
                if code.is_dead() {
                    dead = true;
                } else {
                    unit_switch_value = true;
                }
                break;
            }
            if matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
            ) {
                lambda_frame_open = true;
            }
            self.operand_lines.binds_external_operand = enclosing_operands.is_some()
                && !lambda_frame_open
                && self.feeds_lambda_receiver(&stmts[index..], value);
            self.emit(statement, code);
            self.operand_lines.binds_external_operand = false;
            if self.discarding_diverges(statement) {
                self.record_dead_lambda_locals(&stmts[index + 1..], value, code);
                self.mark_dead_returns(&stmts[index + 1..], code);
                dead = true;
                break;
            }
            code.restore_stack(&base);
        }
        let mut discard_after_frame_close = None;
        let mut discard_after_scope = None;
        let mut retains_postfix_temporary = false;
        let mut close_lambda_before_locals = false;
        let mut emit_after_frame_close = None;
        let mut load_after_brace = None;
        let mut discard_after_frame = unit_switch_value.then_some(1);
        let mut close_discarded_provider_frame = None;
        if !dead && !optimized_postfix {
            if let Some(value) = value {
                let defers_return_this =
                    opens_lambda_frame && self.contains_unit_inline_return(&stmts);
                if !defers_return_this {
                    self.mark_statement_line(value, code);
                }
                if let Some(result) = discarded_frame_result {
                    let expression = result.expression();
                    close_discarded_provider_frame = (!result.is_owned()).then_some(expression);
                    discard_after_frame = self.emit_discarded_frame_result(value, expression, code);
                } else if closes_lambda_before_locals {
                    let (effects, unit) = lambda_unit_after_effects
                        .take()
                        .expect("the Unit lambda-frame shape was identified above");
                    for effect in effects {
                        let base = code.stack_snapshot();
                        self.emit(effect, code);
                        code.restore_stack(&base);
                    }
                    close_lambda_before_locals = true;
                    emit_after_frame_close = Some(unit);
                } else if self.ir.postfix_updates.contains(&block) {
                    self.emit_value(value, code);
                    discard_after_frame_close = Some(value);
                    // kotlinc's preprocessNodeBeforeInline already drops a lambda's postfix nop anchor.
                    retains_postfix_temporary =
                        !(self.within_inline_lambda_frame() || self.in_placed_inline_lambda());
                } else if opens_lambda_frame && self.contains_unit_inline_return(&stmts) {
                    // `also`/`apply` load `return this` after the brace, so `return@also` lands
                    // on that load instead of skipping it.
                    discard_after_frame_close = Some(value);
                    load_after_brace = Some(value);
                } else if opens_lambda_frame {
                    self.emit_value(value, code);
                    discard_after_frame_close = Some(value);
                } else if close_statement_lambda
                    && self.opens_spliced_lambda_frame(&stmts)
                    && self.leaves_lambda_result(value)
                {
                    // kotlinc leaves an inlined lambda's result on the stack until the inline
                    // call has returned to its own line; the statement discards it there.
                    let before = code.stack_height();
                    self.emit_spliced_lambda_value(block, &stmts, value, code);
                    self.mark_lambda_result_return(value, code);
                    let words = code.stack_height() - before;
                    discard_after_frame =
                        (!code.is_dead() && matches!(words, 1 | 2)).then_some(words as u16);
                } else if materialize_tail
                    && !matches!(self.value_ty(value), Ty::Unit | Ty::Nothing)
                    && !self.ends_in_polymorphic_call(value)
                {
                    let mut return_without_pending_discard = false;
                    let physical = match self.ir.expr(value).clone() {
                        // A generic call's erased result is popped as it is: narrowing it to a
                        // reference type exists only for a consumer, while a primitive is unboxed.
                        IrExpr::TypeOp {
                            op: krusty::ir::IrTypeOp::ImplicitCoercion,
                            arg,
                            ..
                        } if self.is_call_result_boundary(value, arg)
                            && !self.diverges(arg)
                            && self.transformed_result(arg).is_none() =>
                        {
                            let before = code.stack_height();
                            self.emit_value(arg, code);
                            match code.stack_height() - before {
                                2 => Ty::Long,
                                _ => Ty::obj("java/lang/Object"),
                            }
                        }
                        // A suspension point the coroutine transformer closes discards its erased
                        // result at the resumption join.
                        IrExpr::TypeOp {
                            op: krusty::ir::IrTypeOp::ImplicitCoercion,
                            arg,
                            ..
                        } if self.transformed_result(arg).is_some() => {
                            self.emit_discarding(value, code);
                            return_without_pending_discard = true;
                            Ty::Unit
                        }
                        _ => self.emit_consumed_operand(value, code),
                    };
                    if !code.is_dead() && !return_without_pending_discard {
                        discard_after_scope = Some(physical);
                    }
                } else {
                    self.emit_discarding(value, code);
                }
            }
        }
        self.terminal_statement_target = None;
        if let Some(index) = discarded_result {
            self.discarded_inline_results.remove(&index);
        }
        // The block's source statements are nested inside the expression its caller is emitting.
        // Once it closes, an instruction consuming the block's value belongs to that enclosing
        // statement, not to the last branch/statement visited inside the block.
        self.statement_line = enclosing_statement_line;
        self.leave_external_operand_scope(enclosing_operands);
        EmittedBlock {
            discard_after_close: discard_after_frame_close,
            discard_after_scope,
            retains_postfix_temporary,
            reserved_inline_stack,
            close_lambda_before_locals,
            emit_after_frame_close,
            discard_after_frame,
            load_after_brace,
            close_discarded_provider_frame,
        }
    }

    /// Open the bracket FixStack saves the caller's operand stack across, at the inline lambda's
    /// frame marker, after the call's operands are stored.
    ///
    /// Where the saved words go follows where kotlinc's FixStack runs over the bracket. In the
    /// method's own body it runs over the finished method, so the words go above every local the
    /// method uses (`LocalVariablesManager`'s initial `maxLocals`): a plain opening marker. Within
    /// an enclosing inline lambda's body (`within_inline_lambda`, read before this expansion enters
    /// its own frame markers) it ran over that lambda's node before the node was copied here
    /// (`MethodInliner.preprocessNodeBeforeInline`), which claimed them ahead of the lambda's own
    /// frame marker: the words are reserved before that marker takes its slot.
    /// `inline_stack_height` is captured at the expansion boundary: declarations before the delayed
    /// marker are stack-neutral, while their nested emission may make the builder's linear counter
    /// drift from that verified boundary. The emitted marker preserves the allocation boundary until
    /// the finished method is normalized; the reservations themselves keep subsequent frame-map
    /// entries above it.
    ///
    /// A copied function's frame, and its operands' debug ranges, start after the saved stack: the
    /// inlined body begins once the caller's operands are stored.
    fn open_inline_stack_at_frame(
        &mut self,
        marker: Option<StackFrameMarker>,
        inline_stack_height: i32,
        within_inline_lambda: bool,
        code: &mut CodeBuilder,
    ) -> Vec<TempSlot> {
        let reserved =
            self.open_inline_stack_at_lambda_frame(inline_stack_height, within_inline_lambda, code);
        if marker == Some(StackFrameMarker::Function) {
            if let Some(frame) = self
                .copied_frames
                .open
                .last_mut()
                .filter(|frame| frame.block_depth == self.block_depth)
            {
                frame.start = u16::try_from(code.bytes.len()).ok();
            }
        }
        reserved
    }

    fn open_inline_stack_at_lambda_frame(
        &mut self,
        inline_stack_height: i32,
        within_inline_lambda: bool,
        code: &mut CodeBuilder,
    ) -> Vec<TempSlot> {
        if !within_inline_lambda {
            open_inline_stack(code);
            return Vec::new();
        }
        let Ok(words) = u16::try_from(inline_stack_height) else {
            self.run.set_emit_error(
                "the operand stack at an inline lambda boundary exceeds the JVM limit".to_string(),
            );
            code.inline_call_marker_with_reserved_locals();
            code.save_inline_stack_prefix();
            return Vec::new();
        };
        let mut reserved = Vec::with_capacity(usize::from(words));
        for _ in 0..words {
            reserved.push(self.frame.enter_temp(TempRole::InlineStackSpill, Ty::Int));
        }
        code.inline_call_marker_with_reserved_locals();
        code.save_inline_stack_prefix();
        reserved
    }

    /// Whether code emitted now belongs to an inline lambda's body: kotlinc builds that body as a
    /// node of its own and normalizes its stack before copying it into the method.
    fn within_inline_lambda_frame(&self) -> bool {
        self.frame.open_inline_frames().any(|marker| {
            matches!(
                self.ir.debug_local_provenance(marker),
                Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
            )
        })
    }

    /// The exact block whose result adaptation must remain inside an inline-stack bracket, or
    /// precede the closing line of its spliced lambda frame.
    pub(super) fn inline_result_coercion_owner(
        &self,
        expression: u32,
        stack_height: i32,
    ) -> Option<InlineResultCoercionOwner> {
        inline_stack_coercion_owner(self.ir, expression, stack_height, &|block, stmts| {
            self.delayed_stack_marker(block, stmts).is_some()
                || self.expansion_requires_empty_stack(block)
        })
        .map(InlineResultCoercionOwner::StackBracket)
        .or_else(|| {
            spliced_lambda_result_owner(self.ir, expression)
                .map(InlineResultCoercionOwner::LambdaFrame)
        })
    }

    fn close_or_defer_inline_stack(
        &mut self,
        block: u32,
        saved: i32,
        reserved: &mut Option<Vec<TempSlot>>,
        code: &mut CodeBuilder,
    ) {
        if let Some(pending) = self
            .inline_coercions
            .pending_for(block)
            .filter(|pending| pending.brackets_stack)
        {
            pending.saved = Some(saved);
            pending.reserved = reserved.take();
        } else {
            close_inline_stack(saved, code);
        }
    }

    fn release_reserved_inline_stack(&mut self, reserved: Option<Vec<TempSlot>>) {
        for slot in reserved.into_iter().flatten().rev() {
            self.frame.leave_temp(slot);
        }
    }

    /// Close the inline stack bracket that an enclosing coercion kept open so its representation
    /// adaptation remains inside FixStack's result boundary.
    pub(super) fn finish_pending_inline_stack_coercion(&mut self, code: &mut CodeBuilder) -> bool {
        let Some(pending) = self.inline_coercions.take_pending() else {
            return false;
        };
        if pending.brackets_stack {
            let Some(saved) = pending.saved else {
                self.inline_coercions.restore_pending(Some(pending));
                return false;
            };
            close_inline_stack(saved, code);
            self.release_reserved_inline_stack(pending.reserved);
        }
        if pending.closes_spliced_frame {
            self.close_spliced_lambda_frame_with(
                pending.block,
                false,
                !pending.restored_call_line,
                pending.lambda_returned,
                code,
            );
            if pending.marks_after_inlined_call {
                code.line_after_inline(self.inside_condition);
            }
        }
        true
    }

    pub(super) fn mark_statement_line(&mut self, statement: u32, code: &mut CodeBuilder) {
        let Some(line) = self.ir.statement_line(statement).filter(|&line| line != 0) else {
            return;
        };
        // A line the inliner copies with the callee's code (an external inline body's own line, the
        // synthetic line of an `@InlineOnly` lambda) stands before the instruction it numbers,
        // whatever the kind of node that instruction belongs to.
        let marked = if crate::line_numbers::is_copied_inline_line(self.ir, statement) {
            self.mark_expression_line(statement, line, code)
        } else {
            line
        };
        self.statement_line = Some(marked);
    }

    /// Close source-local debug ranges declared in the current nested block.
    ///
    /// A callable body stays open through its return, so depth 1 is left alone. An `init` block
    /// is itself that depth when it is the constructor's initializer, and its locals still end at
    /// the block: `force` closes them there.
    pub(super) fn close_scope_locals(&mut self, code: &mut CodeBuilder, force: bool) {
        if !force && self.block_depth <= 1 {
            return;
        }
        let end = code.bytes.len().min(u16::MAX as usize) as u16;
        let depth = self.block_depth;
        let demote_to = self
            .copied_frames
            .body_locals
            .lambda_frame_depth_for_body(depth);
        let mut closed = Vec::new();
        let mut i = 0;
        while i < self.open_locals.len() {
            if self.open_locals[i].depth >= depth {
                if let Some(frame_depth) = demote_to {
                    let local = &mut self.open_locals[i];
                    if local.depth == depth
                        && !local.opens_inline_frame
                        && !local.inline_operand
                        && local.explicit_end.is_none()
                    {
                        local.depth = frame_depth;
                        local.lambda_outermost = true;
                        i += 1;
                        continue;
                    }
                }
                let local = self.open_locals.remove(i);
                // A lambda body's block local is held for the lambda's own scope end.
                if let Some(local) = self.hold_lambda_body_local(depth, local, end) {
                    closed.push(local);
                }
            } else {
                i += 1;
            }
        }
        let closed = self.copied_frames.body_locals.hold(depth, closed);
        self.record_open_locals(
            closed,
            |local| {
                Some(
                    local
                        .explicit_end
                        .unwrap_or(end)
                        .saturating_sub(local.start),
                )
            },
            code,
        );
    }

    /// Record closed locals, `length` giving each one's range, then number the inline frames
    /// their markers close, innermost first.
    pub(super) fn record_open_locals(
        &mut self,
        locals: Vec<OpenLocal>,
        length: impl Fn(&OpenLocal) -> Option<u16>,
        code: &mut CodeBuilder,
    ) {
        // The inliner lists a frame's parameters in parameter order, which is slot order: an
        // omitted parameter is stored after the supplied one that follows it.
        let operands = locals
            .iter()
            .enumerate()
            .filter(|(_, local)| local.parameter_order)
            .map(|(position, _)| position)
            .collect::<Vec<_>>();
        let mut sorted = operands.clone();
        sorted.sort_by_key(|&position| (locals[position].inline_frame, locals[position].slot));
        let mut slots = locals.into_iter().map(Some).collect::<Vec<_>>();
        let moved = sorted
            .iter()
            .map(|&position| slots[position].take())
            .collect::<Vec<_>>();
        for (&position, local) in operands.iter().zip(moved) {
            slots[position] = local;
        }
        let locals = slots.into_iter().flatten().collect::<Vec<_>>();
        let mut frames = Vec::new();
        for local in locals {
            if local.opens_inline_frame {
                frames.extend(
                    local
                        .inline_frame
                        .map(|frame| (frame, local.destructured_lambda)),
                );
            }
            let length = length(&local);
            local.record(length, code);
        }
        frames.sort_unstable();
        for (frame, destructured_lambda) in frames.into_iter().rev() {
            if destructured_lambda {
                code.order_destructured_lambda_locals(frame);
            }
            self.close_inline_scope_frame(frame, code);
        }
    }

    /// Enter a declared value's slot, keyed as a call operand's holder when `holds_operand`. It is
    /// in scope from here, but unassigned until its store: frames recorded before then read the
    /// slot as `top`.
    pub(super) fn enter_unassigned_value(
        &mut self,
        index: u32,
        ty: Ty,
        holds_operand: bool,
    ) -> u16 {
        let key = if holds_operand {
            FrameKey::CallOperand(index)
        } else {
            FrameKey::Value(index)
        };
        let slot = self.frame.enter(key, ty);
        self.slots.insert(index, (slot, ty));
        self.unassigned_values.insert(index);
        slot
    }

    /// Open a lexical slot scope: the value map to restore and the frame point to leave back to.
    pub(super) fn open_slot_scope(&self, code: &CodeBuilder) -> SlotScope {
        SlotScope {
            slots: self.slots.clone(),
            frame: self.frame.mark(),
            inline_local_depth: code.inline_local_scope_depth(),
        }
    }

    /// Close a lexical slot scope: restore the value map and leave the locals declared in it, as
    /// kotlinc's block end does.
    pub(super) fn restore_slot_scope(&mut self, scope: SlotScope, code: &mut CodeBuilder) {
        code.close_inline_local_ranges(scope.inline_local_depth);
        let current = std::mem::take(&mut self.slots);
        let results = self.inline_return_result_values();
        self.slots = close_slot_scope(current, scope.slots, &results, &mut self.unassigned_values);
        self.frame.leave_block(scope.frame);
    }

    /// The innermost inline frame currently owning emitted debug locals.
    pub(super) fn active_inline_frame_identity(&self) -> Option<u64> {
        self.open_locals
            .iter()
            .filter(|local| local.opens_inline_frame)
            .max_by_key(|local| local.start)
            .and_then(|local| local.inline_frame)
    }

    /// Run `emit` inside an implicit callable body scope so nested blocks and inlined calls close
    /// their own debug-local ranges before control leaves the region.
    pub(super) fn with_implicit_callable_scope<T>(
        &mut self,
        emit: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let saved_depth = self.block_depth;
        if self.block_depth == 0 {
            self.block_depth = 1;
        }
        let result = emit(self);
        self.block_depth = saved_depth;
        result
    }

    pub(super) fn with_parameter_default<T>(&mut self, emit: impl FnOnce(&mut Self) -> T) -> T {
        let saved = std::mem::replace(&mut self.in_default_argument, true);
        let result = self.with_implicit_callable_scope(emit);
        self.in_default_argument = saved;
        result
    }
}

/// Follow effect-free value wrappers to the copied block that owns the physical stack boundary.
///
/// Lowering retains these wrappers when a copied inline result crosses a coercion. Since they own
/// no statements or locals, adapting outside them would also move the coercion outside the copied
/// stack bracket.
fn inline_stack_coercion_owner(
    ir: &krusty::ir::IrFile,
    mut expression: u32,
    stack_height: i32,
    brackets_library_expansion: &dyn Fn(u32, &[u32]) -> bool,
) -> Option<u32> {
    if stack_height == 0 {
        return None;
    }
    loop {
        let IrExpr::Block { stmts, value } = ir.expr(expression) else {
            return None;
        };
        let has_lambda_frame = opens_spliced_lambda_frame(ir, stmts);
        if (ir.external_inline_expansions.contains(&expression)
            && brackets_library_expansion(expression, stmts))
            || (ir.is_inline_copy(expression) && has_lambda_frame)
        {
            return Some(expression);
        }
        match (stmts.is_empty(), value) {
            (true, Some(value)) => expression = *value,
            _ => return None,
        }
    }
}

/// The block opening a spliced lambda frame whose result `expression` yields, through only
/// empty value wrappers.
pub(super) fn spliced_lambda_result_owner(
    ir: &krusty::ir::IrFile,
    mut expression: u32,
) -> Option<u32> {
    loop {
        // A `suspendCoroutineUninterceptedOrReturn` block's result is the primitive's, which its
        // body returns after the lambda's frame closes and the suspension is probed.
        if ir.is_unintercepted_suspension(expression) {
            return None;
        }
        let IrExpr::Block { stmts, value } = ir.expr(expression) else {
            return None;
        };
        if opens_spliced_lambda_frame(ir, stmts) {
            return value.is_some().then_some(expression);
        }
        match (stmts.is_empty(), value) {
            (true, Some(value)) => expression = *value,
            _ => return None,
        }
    }
}

pub(super) fn spliced_lambda_implementation(ir: &krusty::ir::IrFile, stmts: &[u32]) -> Option<u32> {
    stmts
        .iter()
        .find_map(|&statement| match ir.debug_local_provenance(statement) {
            Some(IrDebugLocalProvenance::LambdaFrameMarker { implementation, .. }) => {
                Some(implementation)
            }
            _ => None,
        })
}

pub(super) fn opens_spliced_lambda_frame(ir: &krusty::ir::IrFile, stmts: &[u32]) -> bool {
    spliced_lambda_implementation(ir, stmts).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_stack_owner_is_found_through_only_empty_value_wrappers() {
        let mut ir = krusty::ir::IrFile::default();
        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        ir.set_debug_local_provenance(
            marker,
            IrDebugLocalProvenance::LambdaFrameMarker {
                callee: None,
                implementation: 0,
                depth: 1,
                default_entry: false,
            },
        );
        let value = ir.add_expr(IrExpr::UnitInstance);
        let owner = ir.add_expr(IrExpr::Block {
            stmts: vec![marker],
            value: Some(value),
        });
        ir.mark_inline_copy(owner);

        assert_eq!(
            inline_stack_coercion_owner(&ir, owner, 1, &|_, _| true),
            Some(owner)
        );
        assert_eq!(
            inline_stack_coercion_owner(&ir, owner, 0, &|_, _| true),
            None
        );

        let first_wrapper = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(owner),
        });
        let second_wrapper = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(first_wrapper),
        });
        assert_eq!(
            inline_stack_coercion_owner(&ir, second_wrapper, 1, &|_, _| true),
            Some(owner)
        );

        let effect = ir.add_expr(IrExpr::UnitInstance);
        let effectful_wrapper = ir.add_expr(IrExpr::Block {
            stmts: vec![effect],
            value: Some(owner),
        });
        assert_eq!(
            inline_stack_coercion_owner(&ir, effectful_wrapper, 1, &|_, _| true),
            None
        );
    }

    #[test]
    fn closing_a_scope_leaves_only_its_own_values_unassigned() {
        let int = |slot| (slot, Ty::Int);
        // Value 3 is an enclosing body's deferred result; this body numbers its own values too,
        // and declared 1 before the scope and 2 inside it.
        let mut unassigned = HashSet::from_iter([1, 2, 3]);
        let snapshot = HashMap::from_iter([(1, int(0))]);
        let current = HashMap::from_iter([(1, int(0)), (2, int(1))]);
        let slots = close_slot_scope(current, snapshot, &HashSet::default(), &mut unassigned);
        assert_eq!(slots, HashMap::from_iter([(1, int(0))]));
        assert_eq!(unassigned, HashSet::from_iter([1, 3]));
    }

    #[test]
    fn closing_a_scope_keeps_where_an_inline_return_result_was_activated() {
        let int = |slot| (slot, Ty::Int);
        let mut unassigned = HashSet::default();
        let snapshot = HashMap::from_iter([(5, int(2)), (6, int(3))]);
        let current = HashMap::from_iter([(5, int(4)), (6, int(3)), (7, int(2))]);
        let slots = close_slot_scope(current, snapshot, &HashSet::from_iter([5]), &mut unassigned);
        assert_eq!(slots, HashMap::from_iter([(5, int(4)), (6, int(3))]));
        assert_eq!(unassigned, HashSet::default());
    }
}

/// Open a bracket FixStack saves the caller's operand stack across. Its analysis clears the stack at
/// the opening marker, so the expansion inside counts its operands from an empty stack, the way
/// kotlinc's inliner sees the node it copies in: a bracket nested inside saves only what is pushed
/// after this one.
fn open_inline_stack(code: &mut CodeBuilder) {
    code.inline_call_marker(true);
    code.save_inline_stack_prefix();
}

/// Close the bracket [`open_inline_stack`] opened when the caller had `saved` words on the stack:
/// FixStack puts them back under the expansion's result.
fn close_inline_stack(saved: i32, code: &mut CodeBuilder) {
    code.inline_call_marker(false);
    code.restore_inline_stack_prefix(saved);
}

/// The value map after a lexical scope closes: `snapshot`, the map the scope opened with, keeping
/// the binding an inline-return result was activated at inside the scope. Restoring the snapshot's
/// binding would point the result back at the slot it lent to a nested local (`return@run i * 10`
/// would then read `i`).
///
/// Only the values declared in the scope leave `unassigned`. The set also holds the values of the
/// bodies this one is nested in, which number their values separately and are absent from this
/// map. A deferred inline-return result of an enclosing body stays unassigned until its first
/// store: that is what lets a temporary of the nested call borrow the slot it reserves.
fn close_slot_scope(
    current: HashMap<u32, (u16, Ty)>,
    snapshot: HashMap<u32, (u16, Ty)>,
    results: &HashSet<u32>,
    unassigned: &mut HashSet<u32>,
) -> HashMap<u32, (u16, Ty)> {
    let mut slots = snapshot;
    for (value, binding) in current {
        match slots.entry(value) {
            std::collections::hash_map::Entry::Vacant(_) => {
                unassigned.remove(&value);
            }
            std::collections::hash_map::Entry::Occupied(mut held) => {
                if results.contains(&value) {
                    held.insert(binding);
                }
            }
        }
    }
    slots
}

/// An open lexical slot scope; see [`Emitter::open_slot_scope`].
pub(super) struct SlotScope {
    slots: HashMap<u32, (u16, Ty)>,
    frame: Mark,
    inline_local_depth: usize,
}

/// A block expression to emit without closing its slot scope: its id, statements and value.
pub(super) struct OpenBlock {
    pub(super) materialize_tail: bool,
    pub(super) block: u32,
    pub(super) stmts: Vec<u32>,
    pub(super) value: Option<u32>,
}

/// The same-module operand binding in effect when a library inline expansion began.
#[derive(Clone, Copy)]
struct EnclosingOperandBinding(Option<krusty::ir::ExprId>, bool);

/// How a block that may be an external inline expansion enters its inlined body.
#[derive(Clone, Copy, Default)]
pub(super) struct InlineBodyEntry {
    /// The frame marker the caller stack is preserved at, rather than at the block boundary.
    normalize_at_frame: Option<StackFrameMarker>,
    /// The caller's operand stack height when the block began.
    pub(super) stack_height: i32,
    /// Whether the block is emitted inside an enclosing inline lambda's body (see
    /// [`Emitter::open_inline_stack_at_lambda_frame`]).
    pub(super) within_inline_lambda: bool,
    opening: Option<InlineBodyOpening>,
    /// The same-module copied function whose caller state is suspended at its frame marker.
    pub(super) copied_function: Option<u32>,
    /// A discarded same-module inline result emitted inside its copied frame and popped only after
    /// that frame's locals end.
    discarded_frame_result: Option<CopiedFrameTail>,
}

/// The frame marker of an inline copy at which FixStack saves the caller's operand stack.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StackFrameMarker {
    /// A spliced lambda's frame: the inline call's ordinary operands are evaluated before it.
    Lambda,
    /// A copied function's frame, after its operands are bound: the body requires an empty stack
    /// on entry ([`Emitter::copied_function_requires_empty_stack`]).
    Function,
}

impl StackFrameMarker {
    fn opens_at(self, ir: &krusty::ir::IrFile, statement: u32) -> bool {
        matches!(
            (self, ir.debug_local_provenance(statement)),
            (
                Self::Lambda,
                Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
            ) | (
                Self::Function,
                Some(
                    IrDebugLocalProvenance::FunctionFrameMarker { .. }
                        | IrDebugLocalProvenance::AccessorFrameMarker { .. }
                )
            )
        )
    }
}

/// The position of an external inline expansion's first frame marker, after the bindings of the
/// call's operands, and the call line its opening `nop` carries.
#[derive(Clone, Copy)]
struct InlineBodyOpening {
    block: u32,
    marker_index: usize,
    /// The expansion opens its own function frame, so the statements before it bind the inline
    /// callable's parameters.
    binds_operands: bool,
    receiver_anchor: Option<usize>,
    line: Option<u32>,
}

pub(super) struct EmittedBlock {
    discard_after_scope: Option<Ty>,
    pub(super) discard_after_close: Option<u32>,
    /// A non-`iinc` postfix statement keeps its old-value temporary through block close.
    pub(super) retains_postfix_temporary: bool,
    pub(super) reserved_inline_stack: Option<Vec<TempSlot>>,
    /// A statement-position spliced lambda whose `Unit` value follows its effects closes on the
    /// brace while its frame locals are still live, before the surrounding lexical scope ends.
    pub(super) close_lambda_before_locals: bool,
    /// The trailing `Unit` is emitted after the lambda's marker/local range closes. A retained
    /// mapped inline-return line becomes its own `nop`; an ordinary discarded `Unit` emits none.
    pub(super) emit_after_frame_close: Option<u32>,
    /// A discarded `return this` loaded after the lambda brace join.
    pub(super) load_after_brace: Option<u32>,
    /// Physical JVM words left by a discarded copied result and popped after its frame ends.
    pub(super) discard_after_frame: Option<u16>,
    /// A provider-owned tail closes on its declaration line while copied-frame locals remain live;
    /// the delayed pop follows only after those locals end.
    close_discarded_provider_frame: Option<u32>,
}

fn discard_stack_words(words: u16, code: &mut CodeBuilder) {
    match words {
        1 => code.pop(),
        2 => code.pop2(),
        _ => unreachable!("a JVM value occupies one or two words"),
    }
}

/// A source local whose debug range is open: declared in the block at `depth`, live in `slot`
/// from `start`.
pub(super) struct OpenLocal {
    pub(super) depth: usize,
    pub(super) slot: u16,
    pub(super) start: u16,
    pub(super) name: String,
    pub(super) descriptor: String,
    /// This local binds an inline call operand and starts with the next emitted inline frame,
    /// after all operands have been evaluated, rather than at its own store.
    pub(super) inline_operand: bool,
    /// This local is a parameter of an expanded function: the inliner lists those in parameter
    /// order, unlike the operands of a spliced lambda's invocation, which it stores last first.
    pub(super) parameter_order: bool,
    /// Identity of the inline frame this entry belongs to. This is emission provenance, not a JVM
    /// spelling: locals opened before a frame marker are rebound when that marker is emitted.
    pub(super) inline_frame: Option<u64>,
    /// Whether this entry is the marker that opens `inline_frame`.
    pub(super) opens_inline_frame: bool,
    /// A lambda marker is listed ahead of locals its body already recorded. A function marker
    /// follows locals of its frame whose ranges ended before the marker. A local that ends with
    /// the marker stays after `$i$f$`, and operands still open are recorded after it.
    pub(super) precedes_recorded_locals: bool,
    pub(super) destructured_parameter_component: bool,
    /// A row kotlinc lists ahead of the marker that opens its frame: a default lambda's parameter,
    /// stored again inside the frame the marker names.
    pub(super) precedes_marker: bool,
    pub(super) destructured_lambda: bool,
    /// Where the range ends when that is before its block does: a `do…while` body's local that the
    /// condition does not read ends where the condition starts.
    pub(super) explicit_end: Option<u16>,
    /// Declared in the outermost scope of an inlined lambda's body, whatever block depth the
    /// emitter reached it at (a local return wraps the body in blocks of its own).
    pub(super) lambda_outermost: bool,
    pub(super) finally: super::try_emission::FinallyLocalState,
}

impl OpenLocal {
    /// Record the closed range in the method's `LocalVariableTable` with its inline-frame
    /// ownership, so marker order does not depend on lexical scope-close timing.
    pub(super) fn record(self, length: Option<u16>, code: &mut CodeBuilder) {
        let ranges = self.finally.split(self.start, length, code.bytes.len());
        for (start, seg_len) in ranges {
            let entry = (
                start,
                seg_len,
                self.slot,
                self.name.clone(),
                self.descriptor.clone(),
            );
            if self.opens_inline_frame {
                let frame = self.inline_frame.expect("marker frame");
                code.insert_inline_frame_marker(
                    frame,
                    self.depth,
                    self.precedes_recorded_locals,
                    entry,
                );
            } else if let Some(frame) = self.inline_frame {
                if self.precedes_marker {
                    code.add_inline_frame_catch(frame, entry);
                } else if self.destructured_parameter_component {
                    code.add_inline_frame_parameter_component(frame, entry);
                } else if self.inline_operand {
                    code.add_inline_frame_operand(frame, entry);
                } else {
                    let scope = if self.lambda_outermost {
                        InlineLocalScope::LambdaOutermost
                    } else {
                        InlineLocalScope::Block(self.depth)
                    };
                    code.add_inline_frame_local(frame, scope, entry);
                }
            } else {
                code.add_local_entry(entry.0, entry.1, entry.2, &entry.3, &entry.4);
            }
        }
    }
}

/// The caller state a copied inline-function body suspends: the line in effect at the call,
/// whether the call stands in a condition, and the enclosing call's operand binding it may be.
struct CopiedFunctionCaller {
    line: Option<u16>,
    inside_condition: bool,
    operand_binding: Option<u32>,
}

/// A same-module callee's frame that has opened and awaits its frame marker.
pub(super) struct PendingCopiedFrame {
    /// The block holding the expansion's statements, and so its marker: a marker in a deeper
    /// block belongs to an inline call evaluated inside it.
    pub(super) block_depth: usize,
    /// Where the frame opened, once an omitted parameter's default has begun it ahead of the
    /// marker; the supplied operands' debug ranges start there.
    pub(super) start: Option<u16>,
    /// The first omitted parameter's declaration, when the frame opened at its default. kotlinc
    /// inlines the callee's real body inside its `$default` stub, so the line mapper has forgotten
    /// the default's line when the body begins and writes it again.
    pub(super) default: Option<u32>,
    /// The frame's measurement of how far the callee's defaults reached, which the real body's
    /// marker lies above: the stub's locals keep their slots to its end.
    pub(super) enclosing_peak: u16,
    /// How many inline scopes the method had numbered when the frame opened, under
    /// `-Xuse-inline-scopes-numbers`: an inline call the defaults ran numbered more.
    pub(super) scopes_numbered: Option<i32>,
    /// The stub's own scope, reserved before the nested scopes that its defaults number.
    pub(super) default_body_scope: Option<i32>,
    /// The stub call's line before copying its first default expression into the caller.
    pub(super) default_call_line: Option<u16>,
}

/// What a same-module expansion's frame tracks between its first operand and its marker.
#[derive(Default)]
pub(super) struct CopiedFrames {
    /// Expansions whose frame has opened and awaits its marker, innermost last.
    pub(super) open: Vec<PendingCopiedFrame>,
    /// The omitted parameters of the expansion whose operands are being stored, by local index,
    /// that have not yet taken their slots.
    pub(super) default_slots: Vec<(u32, u32)>,
    /// An explicit caller-line restoration awaiting this value expression's after-inline hook.
    pub(super) caller_line: Option<super::debug_lines::CopiedCallerLine>,
    /// The body locals of a plain inline function's frame, held until the frame ends.
    pub(super) body_locals: super::copied_frame_body_locals::CopiedFrameBodyLocals,
}

/// The jump kotlinc's inliner leaves where it replaces a return that falls through: to the
/// instruction right after it.
fn jump_to_next(code: &mut CodeBuilder) {
    let end = code.new_label();
    code.goto(end);
    code.bind(end);
}

/// The narrowing of a block's trailing call result that waits for the block's locals to end.
enum PendingResultCast {
    /// An ordinary call's erased `Object` result, narrowed to this type.
    Call(Ty, Option<u32>),
    /// A suspension point's erased result, narrowed to the callee's declared result.
    Suspension(Ty),
}

/// The expression a spliced lambda returns, and the inline-return frame store that carries it.
struct LambdaReturn {
    returned: u32,
    stored_by: Option<u32>,
}
