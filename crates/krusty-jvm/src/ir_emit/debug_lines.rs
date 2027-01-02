//! Source-line attribution at common-IR expression boundaries.
//!
//! Common lowering owns source locations. This module is the JVM debug-info boundary that turns
//! those locations into `LineNumberTable` marks without teaching expression emission how the maps
//! are represented.

use krusty::ir::{ExprId, IrExpr, IrFile, IrTypeOp, NullCheck};
use krusty::jvm::classfile::CodeBuilder;

use super::Emitter;

pub(super) struct CopiedCallerLine {
    expression: ExprId,
    line: u16,
    pc: usize,
    entries: usize,
}

impl CopiedCallerLine {
    pub(super) fn at(expression: ExprId, line: u16, code: &CodeBuilder) -> Self {
        Self {
            expression,
            line,
            pc: code.bytes.len(),
            entries: code.line_entry_count(),
        }
    }
}

#[derive(Default)]
pub(super) struct OperandLines {
    /// The `&&`/`||` operand whose line is marked again before the jump that consumes it.
    pub(super) short_circuit_operand_line: Option<ExprId>,
    /// A plain local supplied in place to an inline call loads without its own line.
    pub(super) suppress_unsigned_local_line: bool,
    /// The variable being emitted binds an operand of a library inline expansion, before the
    /// expansion's lambda frame opens.
    pub(super) binds_external_operand: bool,
    /// Expression whose `evaluated_result_end_line` `nop` is omitted because a scratch inline
    /// lambda node marks that closing line on its own return instruction instead.
    pub(super) omitted_evaluated_result_end: Option<ExprId>,
    /// The frame about to close ends in code that never falls off its end, so only the local
    /// returns that jump to its join reach what follows.
    pub(super) frame_joined_only_by_jumps: bool,
    /// The block that leaves its trailing suspension's result on the stack for the discarding
    /// caller of the copied function it ends, instead of popping it before the frame's return.
    pub(super) retained_suspension_tail: Option<u32>,
    /// The suspension point being closed whose erased result stays on the stack for that caller.
    pub(super) retained_suspension_result: Option<u32>,
    /// The call line marked at a receiver's or lambda parameter's store: the declaration that
    /// takes it (an operand of the receiver that declares locals of its own does not), the block
    /// it belongs to and the line (see [`Emitter::loads_value_class_local_receiver`]).
    pub(super) value_class_receiver_line: Option<(ExprId, ExprId, u32)>,
    /// The receiver variable whose store the call line was just marked at: its initializer's own
    /// line is not marked again ahead of the store.
    pub(super) receiver_line_written: Option<ExprId>,
    /// The expansion block whose opening `nop` was written ahead of its lambda parameter's store:
    /// kotlinc opens the inlined body with it, and the parameter is stored inside the body.
    pub(super) opening_nop_written: Option<ExprId>,
    /// Top-level implicit scalar-unboxing coercion (`coercion_expr`, `line_owner`, `line`) whose
    /// consumer marks its source line before unboxing (e.g., `&&`/`||`/`!` unboxing an inlined
    /// generic Boolean result before the jump).
    pub(super) pre_unbox_line: Option<(ExprId, ExprId, u32)>,
    /// A value class's box whose consumer marks the boxed value's line once that value is evaluated,
    /// ahead of the box (see [`Emitter::marking_boxed_operand`]).
    pub(super) marked_box: Option<ExprId>,
    /// The operand of the coercion that narrows the initializer of a vararg's array temporary,
    /// when that operand is a bytecode-inlined call. kotlinc declares the temporary as a variable
    /// and marks its initializer's line again after the inlined body, before the narrowing cast.
    pub(super) array_temporary_initializer: Option<ExprId>,
    /// How each emitted property read was physically realized, by that read, for the platform-value
    /// check that may wrap it (see [`Emitter::emit_null_assertion_check`]).
    pub(super) property_read_realizations:
        krusty::fx_hash::HashMap<ExprId, super::null_assertions::PropertyReadRealization>,
    /// The lines of the values dropped while each local's initializer was evaluated.
    pub(super) discarded_values: super::discarded_value_lines::DiscardedValueLines,
}

fn first_block_expression(ir: &IrFile, block: ExprId) -> ExprId {
    let mut expression = block;
    loop {
        let krusty::ir::IrExpr::Block { stmts, value } = ir.expr(expression) else {
            return expression;
        };
        let Some(&first) = stmts.first().or(value.as_ref()) else {
            return expression;
        };
        expression = first;
    }
}

/// `block`'s first statement (its value when it has none), or `block` itself when it is not a
/// block: kotlinc's `firstChild` of a `finally` expression.
fn first_statement(ir: &IrFile, block: ExprId) -> ExprId {
    match ir.expr(block) {
        IrExpr::Block { stmts, value } => {
            stmts.first().or(value.as_ref()).copied().unwrap_or(block)
        }
        _ => block,
    }
}

/// An initializer store marks its own line again before the store (`visitFieldAccess`), which
/// writes an entry once its value moved the line or an inlined value made the mapper forget it.
pub(super) fn restore_initializer_store_line(line: Option<u32>, code: &mut CodeBuilder) {
    if let Some(line) = line.filter(|&line| line != 0) {
        code.mark_line(line);
    }
}

/// Mark a loop's own line at control lowering generated for it: a `for` loop's update and exit
/// test, and the bottom condition of its `do…while` shape.
///
/// kotlinc's `ForLoopsLowering` builds that control at the loop's offsets, and its codegen marks it
/// like any other expression, so after the body the loop's line comes back at the first instruction
/// of the update (`line 7: 74` after the body's `line 8`). `None` — a loop emitted with no statement
/// line in effect — marks nothing, as a node without offsets does in kotlinc.
pub(super) fn mark_loop_control(loop_line: Option<u32>, code: &mut CodeBuilder) {
    if let Some(line) = loop_line {
        if line != 0 {
            code.mark_line(line);
        }
    }
}

impl Emitter<'_> {
    /// Whether the line after an inlined call is restored for a call whose result is consumed by
    /// a condition, or by the elvis whose left value is a safe call (kotlinc's
    /// `markLineNumberAfterInlineIfNeeded`). Every after-inline line decision shares this rule.
    pub(super) fn restores_line_after_inline(&self) -> bool {
        self.inside_condition || self.inside_folded_elvis_safe_call
    }

    /// Mark the line a catch-all finalizer copy's block emission marks first.
    ///
    /// A `finally` is emitted inline on the normal path and again at a handler entry, which marks
    /// its first expression's line like any mark. Mapping through the first expression's inline
    /// provenance gives a copied finalizer the caller line that its body uses, rather than the
    /// callee's raw line.
    pub(super) fn mark_finalizer_handler_entry(&mut self, block: ExprId, code: &mut CodeBuilder) {
        let mut expression = first_block_expression(self.ir, block);
        let rooted = loop {
            if let Some(line) = self.ir.statement_line(expression) {
                break Some((line != 0).then_some((expression, line)));
            }
            let krusty::ir::IrExpr::Block { stmts, value } = self.ir.expr(expression) else {
                break None;
            };
            let Some(&first) = stmts.first().or(value.as_ref()) else {
                break None;
            };
            expression = first;
        };
        // kotlinc marks the `finally` block's first statement at its start offset whatever that
        // statement is. One that roots no statement line of its own, such as a null-safe call
        // lowered to a temporary and a branch, still starts on a source line.
        let entry = rooted.unwrap_or_else(|| {
            let first = first_statement(self.ir, block);
            let mut candidate = first;
            let anchor = loop {
                if let Some(anchor) = self.safe_call_chain_start_anchor(candidate) {
                    break anchor;
                }
                let IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } = *self.ir.expr(candidate)
                else {
                    break first;
                };
                candidate = arg;
            };
            self.ir
                .start_line(anchor)
                .or_else(|| self.ir.source_line(anchor))
                .filter(|&line| line != 0)
                .map(|line| (anchor, line))
        });
        if let Some((expression, line)) = entry {
            let line = self.mapped_expression_line(expression, line);
            // kotlinc marks the first child of the `finally` before the handler's store; the
            // normal-path copy left the block's closing line in effect (`mark_block_exit`), so a
            // finalizer on another line writes an entry here.
            code.mark_line(line);
        }
    }

    /// Advance the line in effect through the `Unit` returns that follow a statement which cannot
    /// complete. kotlinc generates them before its dead-code pass removes them, and each marks its
    /// line once its value is evaluated, so the live code after them restates its own line rather
    /// than finding it already in effect: `leaf(d); return` at the end of a suspend function's
    /// branch is one returning call, then the explicit `return` on its own line, dead.
    pub(super) fn mark_dead_returns(&mut self, dead: &[ExprId], code: &mut CodeBuilder) {
        for &statement in dead {
            let returns_unit = match self.ir.expr(statement) {
                IrExpr::Return(None) => true,
                IrExpr::Return(Some(value)) => matches!(self.ir.expr(*value), IrExpr::UnitInstance),
                _ => false,
            };
            if returns_unit {
                self.mark_return(statement, code);
            }
        }
    }

    /// Mark the actual return instruction after any active `finally` blocks have run.
    ///
    /// An implicit expression-body return uses the body's closing line. An explicit return uses
    /// its own source line, which matters when a finalizer changed the line in effect before
    /// control comes back to the pending return. A copied inline return keeps that semantic line,
    /// while this JVM boundary maps it through the enclosing class's source map like every other
    /// copied expression.
    pub(super) fn mark_return(&mut self, returned: ExprId, code: &mut CodeBuilder) {
        if let Some(line) = self
            .ir
            .implicit_return_end_line(returned)
            .or_else(|| self.ir.source_line(returned))
            .or_else(|| self.ir.statement_line(returned))
        {
            self.mark_expression_line(returned, line, code);
        }
    }

    /// Restate an intrinsic call's line right before its own instruction, after its operands, as
    /// kotlinc's intrinsic function does once it has generated them (`arraylength` of `.size`,
    /// `ineg` of `unaryMinus()`, the conversion of `toLong()`). Only an expression that states
    /// its line before its operands is such an intrinsic call.
    pub(super) fn mark_intrinsic_instruction(
        &mut self,
        expression: ExprId,
        code: &mut CodeBuilder,
    ) {
        if !crate::line_numbers::states_line_before_operands(
            self.ir,
            self.default_call_operands,
            expression,
        ) {
            return;
        }
        if let Some(line) = self.ir.source_line(expression) {
            self.mark_expression_line(expression, line, code);
        }
    }

    /// Mark the lines a value expression owns on entry, before it emits anything: its start when
    /// its kind marks there, then a suspend callee's call line (see
    /// [`Self::mark_suspend_call_line`]).
    pub(super) fn mark_value_entry_lines(
        &mut self,
        expression: ExprId,
        code: &mut CodeBuilder,
    ) -> Option<super::safe_calls::ActiveSafeCallChain> {
        let active_chain = self.mark_safe_call_chain_start(expression, code);
        // The innermost selector of a folded chain marks after its receiver is evaluated (its
        // guard), not before it.
        if !self.is_innermost_safe_call_chain_member(expression) {
            self.mark_value_expression_start(expression, code);
        }
        self.mark_suspend_call_line(expression, code);
        active_chain
    }

    /// Mark a suspend callee's call line before anything its call generates, receiver and
    /// arguments included. kotlinc's `visitCall` does so for every suspend callee, so the line is
    /// in effect before the coroutine transformer spills around the call (KT-66413); the
    /// receiver's own line, when it starts another line, follows at the same offset: the line
    /// mapper keeps every entry it writes, so both stand. A call already marked at its start
    /// writes nothing more here.
    ///
    /// `expression` may be a cast of the call's generic result: the cast starts where the call
    /// does and carries the call's line when the call node itself does not.
    pub(super) fn mark_suspend_call_line(&mut self, expression: ExprId, code: &mut CodeBuilder) {
        let Some(call) = self.suspend_call_under_result_casts(expression) else {
            return;
        };
        // A generated call marks its line only at its dispatch: it has no source start of its own.
        if self.ir.dispatch_line(call).is_some() {
            return;
        }
        let line = [call, expression]
            .into_iter()
            .find_map(|node| self.ir.source_line(node));
        let Some(line) = line.filter(|&line| line != 0) else {
            return;
        };
        if !code.is_dead() {
            let line = self.mapped_expression_line(call, line);
            code.mark_line(line);
        }
    }

    /// The suspend call `expression` is, or evaluates under casts of its result.
    pub(super) fn suspend_call_under_result_casts(&self, expression: ExprId) -> Option<ExprId> {
        let mut current = expression;
        while let IrExpr::TypeOp {
            op: IrTypeOp::Cast | IrTypeOp::CastNonNull | IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.ir.expr(current)
        {
            current = *arg;
        }
        self.calls_suspend_callee(current).then_some(current)
    }

    pub(super) fn calls_suspend_callee(&self, call: ExprId) -> bool {
        if self.ir.suspend_calls.contains_key(&call) {
            return true;
        }
        let function = match self.ir.expr(call) {
            IrExpr::Call { callee, .. } => callee.source_function(),
            IrExpr::MethodCall { class, index, .. } => self
                .ir
                .classes
                .get(*class as usize)
                .and_then(|class| class.methods.get(*index as usize))
                .copied(),
            _ => None,
        };
        function.is_some_and(|function| self.ir.suspend_funs.contains(&function))
    }

    /// Emit `node`; an expansion whose operands are in place marks its line after them, ahead of
    /// their code (`CodeBuilder::mark_in_place_call_line`), used or discarded.
    pub(super) fn emit_value_node_after_operand_marks(
        &mut self,
        e: u32,
        node: &IrExpr,
        code: &mut CodeBuilder,
    ) {
        let in_place = crate::line_numbers::is_in_place_expansion(self.ir, e);
        let call_anchor = (
            code.line_entry_count(),
            code.bytes.len().min(usize::from(u16::MAX)) as u16,
        );
        self.emit_value_node(e, node, code);
        if in_place {
            if let Some(line) = self.expression_start_line(e) {
                code.mark_in_place_call_line(call_anchor.0, call_anchor.1, line);
            }
        }
    }

    /// A conversion realizing an inlined getter (`Char.code`) whose operand kotlinc cannot move
    /// to where the body loads it: the call's line follows the operand, ahead of the conversion,
    /// on a `nop` that stays when the body adds no instruction before the next line.
    pub(super) fn mark_in_place_conversion_after_unmovable_operand(
        &mut self,
        expression: u32,
        operand: u32,
        code: &mut CodeBuilder,
    ) {
        if !crate::line_numbers::is_in_place_expansion(self.ir, expression)
            || super::in_place_arguments::arguments_movable(self.ir, &[operand], self)
        {
            return;
        }
        if let Some(line) = self.expression_start_line(expression) {
            code.mark_line_keeping_nop(line);
        }
    }

    pub(super) fn emit_value_expression(&mut self, e: u32, code: &mut CodeBuilder) {
        if let Some(&(slot, ty)) = self.held_invoke_results.get(&e) {
            crate::ir_emit::load(ty, slot, code);
            return;
        }
        let active_chain = if crate::line_numbers::is_in_place_expansion(self.ir, e) {
            self.mark_suspend_call_line(e, code);
            None
        } else {
            self.mark_value_entry_lines(e, code)
        };
        let closing_call = self.ir.evaluated_result_end_line(e).and_then(|line| {
            let call = self.last_branch_suspension(e)?;
            let previous = self
                .transformed_suspensions
                .closing_line_before_cast
                .insert(
                    call,
                    super::transformed_suspensions::ClosingLineBeforeCast {
                        owner: e,
                        line,
                        owner_depth: self.block_depth,
                    },
                );
            Some((call, previous))
        });
        // Mark a machine-owned suspension at its post-splice location.
        let suspension = self.machine_before(e, code);
        self.open_transformed_suspension(e, code);
        let node = self.ir.expr(e).clone();
        self.emit_value_node_after_operand_marks(e, &node, code);
        self.mark_after_inlined_call(e, code);
        self.probe_intrinsic_suspension(e, code);
        self.machine_after(suspension, code);
        self.close_declared_suspension(e, code);
        if !code.is_dead() && self.operand_lines.omitted_evaluated_result_end != Some(e) {
            if let Some(line) = self.ir.evaluated_result_end_line(e) {
                self.mark_expression_line(e, line, code);
                code.nop();
            }
        }
        if let Some((call, previous)) = closing_call {
            if let Some(previous) = previous {
                self.transformed_suspensions
                    .closing_line_before_cast
                    .insert(call, previous);
            } else {
                self.transformed_suspensions
                    .closing_line_before_cast
                    .remove(&call);
            }
        }
        self.finish_safe_call_chain(active_chain);
    }

    /// Mark `expression`'s own line, mapping a same-module inline copy through the class's SMAP.
    /// Common IR supplies the semantic declaration owner, the callee's source file, and the call
    /// line; this boundary chooses JVM source paths and output line numbers.
    ///
    /// Callers mark where kotlinc's visitor marks the node's kind: its start for a node
    /// [`crate::line_numbers::marks_line_at_start`] names
    /// ([`Self::mark_value_expression_start`]), the instruction that completes it otherwise.
    pub(super) fn mark_expression_start(&mut self, expression: ExprId, code: &mut CodeBuilder) {
        // An in-place expansion marks after its operands (`emit_value_expression`), never at its
        // start or at the invoke that ends the expanded body.
        if crate::line_numbers::is_in_place_expansion(self.ir, expression) {
            return;
        }
        if let Some(line) = self.expression_start_line(expression) {
            if self
                .ir
                .external_frame_lines
                .get(&expression)
                .is_some_and(|frame| frame.restate)
            {
                code.inlined_line(u16::try_from(line).unwrap_or(u16::MAX));
            } else {
                code.mark_line(line);
            }
        }
    }

    /// The output line [`Self::mark_expression_start`] marks for `expression`, mapped through the
    /// class SMAP for an inline copy.
    pub(super) fn expression_start_line(&mut self, expression: ExprId) -> Option<u32> {
        if self.ir.callable_scopes.contains(&expression)
            || self.ir.dispatch_line(expression).is_some()
            || crate::line_numbers::is_offsetless_empty_factory_array(self.ir, expression)
            || self.ir.short_circuits.contains_key(&expression)
        {
            return None;
        }
        // kotlinc's `visitCall` marks an inline call where its source starts
        // (`markLineNumber(startOffset = true)`), so a call chained onto a receiver on an earlier
        // line opens on the receiver's line; the inlined body's opening `nop` marks the call's own.
        let line = if crate::line_numbers::realizes_inlined_call(self.ir, expression)
            || matches!(
                self.ir.expr(expression),
                IrExpr::NotNullAssert {
                    check: NullCheck::Source,
                    ..
                }
            ) {
            // The `!!` operator's call starts where the whole expression does.
            self.ir.start_line(expression)
        } else {
            self.ir.source_line(expression)
        };
        let line = line.filter(|&line| line != 0)?;
        Some(self.mapped_expression_line(expression, line))
    }

    /// Mark `expression`'s line where kotlinc marks an intrinsic call before its operands (the
    /// `andand`/`oror` intrinsic's own mark). Operand code marking another line at this same offset
    /// keeps the entry, as kotlinc's line table does.
    pub(super) fn mark_line_before_operands(&mut self, expression: ExprId, code: &mut CodeBuilder) {
        let Some(line) = self.ir.source_line(expression) else {
            return;
        };
        if line != 0 && !code.is_dead() {
            let line = self.mapped_expression_line(expression, line);
            code.mark_line(line);
        }
    }

    /// Mark `line`, mapping an inline copy through the class SMAP. Returns the line written into
    /// the `LineNumberTable` (the mapped output line when a map answers), or `0` when `line` is
    /// `0` and nothing is marked.
    pub(super) fn mark_expression_line(
        &mut self,
        expression: ExprId,
        line: u32,
        code: &mut CodeBuilder,
    ) -> u32 {
        if line == 0 {
            return 0;
        }
        let restate = self
            .ir
            .external_frame_lines
            .get(&expression)
            .is_some_and(|frame| frame.restate);
        let line = self.mapped_expression_line(expression, line);
        if restate {
            code.inlined_line(u16::try_from(line).unwrap_or(u16::MAX));
        } else {
            code.mark_line(line);
        }
        line
    }

    /// The call line of the outermost same-module expansion `expression` was copied under.
    pub(super) fn outermost_inline_call_line(&self, expression: ExprId) -> Option<u16> {
        self.ir
            .inline_copy_provenance(expression)
            .and_then(|provenance| provenance.iter().rev().find_map(|frame| frame.call_line))
            .and_then(|line| u16::try_from(line).ok())
    }

    pub(super) fn mapped_expression_line(&mut self, expression: ExprId, line: u32) -> u32 {
        // A line of an external inline declaration's own body maps through the class's SMAP under
        // the call that expanded it (kotlinc's `mapLineNumber` for the inline interval).
        if let Some(frame) = self.ir.external_frame_lines.get(&expression).cloned() {
            return self.map_external_frame_line(&frame);
        }
        // An `@InlineOnly` expansion's lambda marker separates the call's line from a lambda body
        // starting on that same line with the target's synthetic inline line (kotlinc's
        // `mapSyntheticLineNumber(1)`, recorded as `fake.kt`). Inside a copied inline body it is
        // the outermost call's, as every other line of the copy is.
        if self.ir.inline_synthetic_lines.contains(&expression) {
            let claimable = u16::try_from(self.ir.source_line_count)
                .unwrap_or(u16::MAX)
                .max(1);
            let call_site = self
                .ir
                .inline_copy_provenance(expression)
                .and_then(|provenance| provenance.iter().rev().find_map(|frame| frame.call_line))
                .map(|line| u16::try_from(line).unwrap_or(u16::MAX));
            if let Some(synthetic) = self
                .cw
                .source_map_for_inlining(claimable)
                .and_then(|map| map.map_synthetic_line(1, call_site))
            {
                return u32::from(synthetic);
            }
        }
        // A class regenerated from a foreign inline declaration keeps that declaration file as
        // its primary source. Unprovenanced expressions are the caller's lambda body spliced into
        // the copy; map those under the current source without inventing an inline-call debug
        // stratum. Expressions cloned from the declaration implementation carry its exact source
        // identity and retain their raw primary lines.
        if let Some(template) = self.regenerated_inline_template() {
            let provenance = self.ir.inline_copy_provenance(expression);
            // The declaration body and a lambda supplied by its caller can live in the same file.
            // Their stable function identities, not that shared file identity, decide which path
            // owns the line in the regenerated class's source map.
            if provenance
                .and_then(|frames| frames.last())
                .is_some_and(|frame| frame.function == template)
            {
                return line;
            }
            let source = provenance
                .and_then(|frames| frames.last())
                .map(|frame| frame.source)
                .or_else(|| self.foreign_copy_source())
                .or_else(|| self.ir.source_debug.current());
            if let Some(source) = source {
                // A default lambda's body, copied into the regenerated class, is the callee's code
                // of the lambda's own class.
                let default_lambda_frame = provenance
                    .and_then(|frames| frames.last())
                    .filter(|frame| self.ir.lambda_class_names.contains_key(&frame.function));
                let mapped = if let Some(frame) = default_lambda_frame {
                    self.copied_inline_file(frame.function, frame.owner, frame.source)
                } else if self.ir.source_debug.is_current(source) {
                    self.ir.source_debug.file(source).map(|identity| {
                        let owner = self.function.and_then(|function| {
                            super::lambda_class_names::copy_caller_owner(
                                self.ir,
                                function,
                                &self.facade,
                            )
                        });
                        (
                            identity.name.to_string(),
                            owner.unwrap_or_else(|| self.facade.clone()),
                        )
                    })
                } else {
                    match provenance.and_then(|frames| frames.last()) {
                        Some(frame) => {
                            self.copied_inline_file(frame.function, frame.owner, frame.source)
                        }
                        // The copy's own code, in the file that declares the function holding
                        // the call.
                        None => self.ir.source_debug.file(source).and_then(|identity| {
                            let owner = super::lambda_class_names::copy_caller_owner(
                                self.ir,
                                self.function?,
                                &self.facade,
                            )?;
                            Some((identity.name.to_string(), owner))
                        }),
                    }
                };
                if let Some((source_file, path)) = mapped {
                    if let Some(mapped) = self.cw.source_map_for_inlining(1).and_then(|map| {
                        map.map_copied_line(
                            &source_file,
                            &path,
                            u16::try_from(line).unwrap_or(u16::MAX),
                            None,
                        )
                    }) {
                        return u32::from(mapped);
                    }
                }
            }
        }
        // The source line stays the declaration's raw line. A nested same-module expansion has
        // several semantic frames, but this physical copy is emitted from the outermost body;
        // kotlinc maps that raw line under the outer call instead of recursively feeding an inner
        // synthetic output line back into the same source map.
        let Some(frame) = self
            .ir
            .inline_copy_provenance(expression)
            .and_then(|provenance| {
                provenance
                    .iter()
                    .rev()
                    .find(|frame| frame.call_line.is_some())
            })
            .copied()
        else {
            return line;
        };
        let call_line = frame
            .call_line
            .expect("an inline frame with a call line was selected");
        // A lambda the caller wrote in this file is the caller's own code, however many inline
        // bodies the splice nests it in: kotlinc keeps its lines as they are. A default lambda
        // is the callee's code and keeps its class mapping.
        if self.ir.lambda_class_names.contains_key(&frame.function)
            && self.ir.source_debug.is_current(frame.source)
            && crate::lambda_classes::inline_default_owner(self.ir, frame.function).is_none()
        {
            return line;
        }
        let Some((source_file, path)) =
            self.copied_inline_file(frame.function, frame.owner, frame.source)
        else {
            return line;
        };
        let claimable = u16::try_from(self.ir.source_line_count)
            .unwrap_or(u16::MAX)
            .max(1);
        self.cw
            .source_map_for_inlining(claimable)
            .and_then(|map| {
                map.map_copied_line(
                    &source_file,
                    &path,
                    u16::try_from(line).unwrap_or(u16::MAX),
                    Some(u16::try_from(call_line).unwrap_or(u16::MAX)),
                )
            })
            .map_or(line, u32::from)
    }

    pub(super) fn regenerated_inline_template(&self) -> Option<krusty::ir::FunId> {
        let function = self.function?;
        if let Some(template) = crate::lambda_classes::specialization_template(self.ir, function) {
            return Some(template);
        }
        // A method of an anonymous object regenerated for an inline call. Its declaration lines
        // keep the inline function's source identity; the caller's spliced lambda does not.
        let class = self
            .ir
            .classes
            .iter()
            .position(|class| class.methods.contains(&function))?;
        let class = u32::try_from(class).expect("class identity fits");
        let specialization = self.ir.specialized_anonymous_classes.get(&class)?;
        match specialization.inline_callee {
            krusty::ir::IrInlineCallee::Module(callable) => {
                self.ir.checked_callable_functions.get(&callable).copied()
            }
            krusty::ir::IrInlineCallee::Dependency(_) => None,
        }
    }

    /// The source file of a call-site copy this file only reads, because the function holding its
    /// call is another file's inline template: that file writes the class.
    fn foreign_copy_source(&self) -> Option<krusty::fir::SourceFileId> {
        let function = self.function?;
        let class = self
            .ir
            .classes
            .iter()
            .find(|class| class.methods.contains(&function))?;
        let template = crate::inner_classes::foreign_copy_template(self.ir, class)?;
        Some(self.ir.foreign_template_source(template)?.source)
    }

    /// The source file and JVM path a copied inline line is mapped under.
    ///
    /// A top-level callee uses the exact facade already resolved for its declaration. A member uses
    /// its semantic classifier. Same-file top-level code uses the current facade.
    fn copied_inline_file(
        &self,
        function: krusty::ir::FunId,
        owner: Option<krusty::types::TypeName>,
        source: krusty::fir::SourceFileId,
    ) -> Option<(String, String)> {
        let identity = self.ir.source_debug.file(source)?;
        // A default lambda's body is the callee's code of the lambda's own class.
        if let Some(class) = self.ir.lambda_class_names.get(&function) {
            return Some((identity.name.to_string(), class.render()));
        }
        let path = owner.map_or_else(
            || {
                if self.ir.source_debug.is_current(source) {
                    Some(self.facade.clone())
                } else {
                    self.ir.foreign_template_facade(function).map(|facade| {
                        krusty::jvm::names::classfile_internal_name_of(facade).to_owned()
                    })
                }
            },
            |owner| Some(krusty::jvm::names::classfile_internal_name_of(owner).to_owned()),
        )?;
        Some((identity.name.to_string(), path))
    }

    /// Mark the `goto` that leaves a `try` after an inlined `finally` copy, through the class
    /// SMAP when the finalizer is an inline copy.
    ///
    /// kotlinc gives that jump the `finally` block's closing line. Without it the finalizer's own
    /// first line stays in effect into the catch-all handler, whose identical mark can then
    /// deduplicate away.
    pub(super) fn mark_block_exit(&mut self, block: ExprId, code: &mut CodeBuilder) {
        if let Some(line) = self.ir.end_line(block) {
            if line != 0 {
                self.mark_expression_line(block, line, code);
            }
        }
    }

    /// Map a line of an external inline declaration's body through the class's source map, under
    /// the call that expanded it; the raw line when no map answers.
    pub(super) fn map_external_frame_line(
        &mut self,
        frame: &krusty::ir::IrExternalFrameLine,
    ) -> u32 {
        let claimable = u16::try_from(self.ir.source_line_count)
            .unwrap_or(u16::MAX)
            .max(1);
        self.cw
            .source_map_for_inlining(claimable)
            .and_then(|map| {
                map.map_line(
                    &frame.file,
                    &frame.path,
                    u16::try_from(frame.line).unwrap_or(u16::MAX),
                    u16::try_from(frame.call_line).unwrap_or(u16::MAX),
                )
            })
            .map_or(frame.line, u32::from)
    }

    pub(super) fn has_retained_mapped_inline_unit_line(&self, expression: ExprId) -> bool {
        self.ir.retains_inline_unit_line(expression)
            && self
                .ir
                .inline_copy_provenance(expression)
                .is_some_and(|provenance| provenance.iter().any(|frame| frame.call_line.is_some()))
            && self.ir.source_line(expression).is_some()
    }

    /// Run `emit` as the emission of a `when` branch condition (kotlinc's `isInsideCondition`).
    pub(super) fn in_condition<R>(&mut self, emit: impl FnOnce(&mut Self) -> R) -> R {
        let outer = std::mem::replace(&mut self.inside_condition, true);
        let result = emit(self);
        self.inside_condition = outer;
        result
    }

    /// Emit a `when` branch condition's jump (kotlinc's `isInsideCondition` around the jump).
    pub(super) fn emit_when_condition(
        &mut self,
        condition: ExprId,
        target: krusty::jvm::classfile::Label,
        jump_when_true: bool,
        code: &mut CodeBuilder,
    ) -> bool {
        self.in_condition(|this| this.emit_cond_branch(condition, target, jump_when_true, code))
    }

    /// kotlinc's `visitConst` for a Boolean: a source constant marks its line on a `nop`, because a
    /// Boolean constant need not be materialized and the debugger still has to stop on its line.
    /// A constant condition is decided statically, so `while (true)`, `do … while (false)` and a
    /// constant `when` branch condition keep their line only through that `nop`. A constant the
    /// compiler generated has no source line and no instruction of its own; the `nop` of a line
    /// that has other instructions is cleaned up with every other redundant `nop`.
    pub(super) fn mark_boolean_constant(&mut self, constant: ExprId, code: &mut CodeBuilder) {
        let lines = self.source_lines(constant);
        self.write_site(
            constant,
            crate::line_numbers::visit_const(true, lines),
            code,
        );
    }

    /// The lines of `expression`'s offsets, as a kotlinc mark site reads them.
    pub(super) fn source_lines(&self, expression: ExprId) -> crate::line_numbers::NodeLines {
        crate::line_numbers::NodeLines {
            source_line: self.ir.source_line(expression),
        }
    }

    /// Write what a kotlinc visit does at its site (`crate::line_numbers::sites`): its line,
    /// mapped through the class's source map for an inline copy, then the `nop` that carries it.
    pub(super) fn write_site(
        &mut self,
        expression: ExprId,
        mark: crate::line_numbers::SiteMark,
        code: &mut CodeBuilder,
    ) {
        let Some(line) = mark.line.filter(|&line| line != 0) else {
            return;
        };
        self.mark_expression_line(expression, line, code);
        if mark.nop_after {
            code.nop();
        }
    }

    /// [`Self::write_site`] for a node that marks where its code starts: the line is the node's
    /// start line (see [`Self::mark_expression_start`]), which an in-place expansion, a callable
    /// scope and a generated call without a source start of their own do not have.
    pub(super) fn write_start_site(
        &mut self,
        expression: ExprId,
        site: fn(crate::line_numbers::NodeLines) -> crate::line_numbers::SiteMark,
        code: &mut CodeBuilder,
    ) {
        if crate::line_numbers::is_in_place_expansion(self.ir, expression) {
            return;
        }
        let Some(line) = self.expression_start_line(expression) else {
            return;
        };
        let mark = site(crate::line_numbers::NodeLines {
            source_line: Some(line),
        });
        // `expression_start_line` already mapped the line through the source map.
        if let Some(line) = mark.line {
            code.mark_line(line);
            if mark.nop_after {
                code.nop();
            }
        }
    }

    /// Put a call's own line back in effect at its physical dispatch.
    ///
    /// A multi-line call's operands each mark their own line as they are pushed, so by the time the
    /// `invoke*` is reached the line in effect is the last operand's. kotlinc puts the call's line
    /// back at the dispatch — but only where the instruction really is a dispatch. An operation
    /// lowered to bytecode that calls nothing keeps the operand's line, and marking it would add an
    /// entry kotlinc does not have.
    ///
    /// Which physical operations dispatch is decided per operation, at the site that selects it,
    /// and every answer is pinned by a complete-table differential in
    /// `tests/expression_line_marks_e2e.rs`:
    ///
    /// - every `IrExpr::Call` callee form, `IrExpr::New`, `IrExpr::MethodCall`;
    /// - `IrExpr::InvokeFunction` — a function value's `FunctionN.invoke`;
    /// - `IrExpr::EnumValueOf` — the member `E.valueOf` realization;
    /// - a property read or write whose accessor is a real method, not a field access;
    /// - the intrinsics whose lowering IS a call: `PrimitiveCompare`'s `Intrinsics.compare`,
    ///   `String.get`'s `charAt`.
    ///
    /// Deliberately NOT dispatches: an array read or write, a field read or write, an arithmetic
    /// or comparison instruction, and the reified `enumValueOf<E>` template — that one is an
    /// INLINE expansion, and kotlinc marks its call SITE instead (see
    /// [`Self::mark_inline_call_site_line`]).
    pub(super) fn mark_dispatch_line(&mut self, expression: ExprId, code: &mut CodeBuilder) {
        self.mark_expression_start(expression, code);
        if let Some(line) = self.ir.dispatch_line(expression) {
            if line != 0 {
                self.mark_expression_line(expression, line, code);
            }
        }
    }

    /// kotlinc's `markLineNumberAfterInlineIfNeeded`, after a node that realizes an inlined call in
    /// place (`SyntheticOriginKind::InlinedCall`), and after an external-inline expansion lowered
    /// from its declaration plan.
    ///
    /// Inside a condition the line in effect is written again at once, for the jump that follows;
    /// anywhere else it is forgotten, so the next mark of any line is written — kotlinc resets its
    /// last line number after an inlined body, which ran under the callee's lines.
    pub(super) fn mark_after_inlined_call(&mut self, expression: ExprId, code: &mut CodeBuilder) {
        let copied_caller_line = self.copied_frames.caller_line.take();
        if !crate::line_numbers::realizes_inlined_call(self.ir, expression) {
            return;
        }
        if self.ir.inline_result_adaptation_restores_caller(expression) {
            // The real checkcast/unbox instruction already restored the caller line. Leave it in
            // effect for a following store or conditional jump; writing it again at that consumer
            // would add a LineNumberTable entry kotlinc does not emit.
            return;
        }
        // The value block may already have registered this call's return to the caller.
        if self.inside_condition
            && copied_caller_line.is_some_and(|restored| {
                expression == restored.expression
                    && code.current_line() == Some(restored.line)
                    && code.bytes.len() == restored.pc
                    && code.line_entry_count() == restored.entries
            })
        {
            return;
        }
        if self
            .inline_coercions
            .defer_mark_after_inlined_call(expression)
        {
            return;
        }
        self.line_after_inlined_body(expression, code);
    }

    /// The line kotlinc marks once an inlined body ends. Past a body that left by `return`,
    /// `break` or `throw` the mark is dead code kotlinc still writes, and its line can survive
    /// (see `line_numbers::DeadLine`).
    pub(super) fn line_after_inlined_body(&self, expression: ExprId, code: &mut CodeBuilder) {
        // kotlinc marks the line only after a call of type `Nothing`; a body that returns
        // something else after its lambda left (`also`, `takeIf`) only forgets the line.
        let bottom = code.is_dead() && self.ends_in_an_exit(expression);
        match self.ir.source_line(expression).filter(|_| bottom) {
            Some(line) if line != 0 => code.line_after_inlined_exit(self.inside_condition, line),
            _ => code.line_after_inline(self.inside_condition),
        }
    }

    /// Whether the value an expansion ends in is itself an exit, as the result of a `Nothing`
    /// call is. A condition that leaves (`takeIf { return }`) does not make the result one.
    fn ends_in_an_exit(&self, expression: ExprId) -> bool {
        match self.ir.expr(expression) {
            IrExpr::Block { stmts, value } => value
                .or_else(|| stmts.last().copied())
                .is_some_and(|tail| self.ends_in_an_exit(tail)),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.ends_in_an_exit(*arg),
            IrExpr::When { branches, .. } => {
                branches.iter().any(|(condition, _)| condition.is_none())
                    && branches.iter().all(|&(_, body)| self.ends_in_an_exit(body))
            }
            _ => self.diverges(expression),
        }
    }

    /// Mark the site of an INLINE call, at the first instruction its expansion emits.
    ///
    /// kotlinc keeps this entry even when the expansion's own first instruction begins on the same
    /// offset and a different line, so both source positions survive: `enumValueOf<E>(\n    s\n)`
    /// records the call's line and its argument's line at one pc. An inline expansion has no
    /// dispatch of its own to return to afterwards — the `invoke*` it ends with belongs to the
    /// inlined body, not to the call — so this REPLACES the dispatch mark rather than joining it.
    pub(super) fn mark_inline_call_site_line(&self, expression: ExprId, code: &mut CodeBuilder) {
        if let Some(line) = self.ir.source_line(expression) {
            if line != 0 {
                code.mark_line(line);
            }
        }
    }
}

/// Whether evaluating `expression` enters a copied lambda source frame nested below
/// `declaration_expression`'s frame.
///
/// Captured-inline specialization keeps the declaration invocation as an effect-free wrapper
/// around the supplied lambda's copied frame. The wrapper deliberately retains its declaration
/// source identity; consumers use this exact provenance transition to restore their own line after
/// the nested value has run.
pub(super) fn enters_nested_copied_lambda_frame(
    ir: &krusty::ir::IrFile,
    declaration_expression: ExprId,
    expression: ExprId,
) -> bool {
    let Some(outer) = ir.inline_copy_provenance(declaration_expression) else {
        return false;
    };
    let outer_depth = outer.len();
    let mut current = expression;
    loop {
        match ir.expr(current) {
            IrExpr::Block { stmts, value } => {
                if stmts.iter().any(|&statement| {
                    matches!(
                        ir.debug_local_provenance(statement),
                        Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker { .. })
                    )
                }) {
                    return ir
                        .inline_copy_provenance(current)
                        .is_some_and(|frames| frames.len() > outer_depth);
                }
                match (stmts.is_empty(), value) {
                    (true, Some(value)) => current = *value,
                    _ => return false,
                }
            }
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => current = *arg,
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::enters_nested_copied_lambda_frame;
    use krusty::ir::{IrDebugLocalProvenance, IrExpr, IrFile};

    #[test]
    fn nested_copied_lambda_frame_is_proven_by_deeper_source_identity() {
        let mut ir = IrFile::default();
        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        ir.set_debug_local_provenance(
            marker,
            IrDebugLocalProvenance::LambdaFrameMarker {
                callee: None,
                implementation: 1,
                depth: 0,
                default_entry: false,
            },
        );
        let value = ir.add_expr(IrExpr::UnitInstance);
        let frame = ir.add_expr(IrExpr::Block {
            stmts: vec![marker],
            value: Some(value),
        });
        let wrapper = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(frame),
        });
        ir.record_inline_copy_owner(wrapper, 0, None, krusty::fir::SourceFileId::from_raw(0));
        ir.copy_inline_copy_mark(wrapper, frame);

        assert!(!enters_nested_copied_lambda_frame(&ir, wrapper, wrapper));

        ir.record_inline_copy_owner(frame, 1, None, krusty::fir::SourceFileId::from_raw(1));
        assert!(enters_nested_copied_lambda_frame(&ir, wrapper, wrapper));
        let coerced = ir.add_expr(IrExpr::type_op(
            krusty::ir::IrTypeOp::ImplicitCoercion,
            wrapper,
            krusty::types::Ty::Unit,
        ));
        assert!(enters_nested_copied_lambda_frame(&ir, wrapper, coerced));

        let effect = ir.add_expr(IrExpr::UnitInstance);
        let effectful = ir.add_expr(IrExpr::Block {
            stmts: vec![effect],
            value: Some(frame),
        });
        ir.copy_inline_copy_mark(wrapper, effectful);
        assert!(!enters_nested_copied_lambda_frame(&ir, wrapper, effectful));
    }
}
