//! Emission state of an inline-return frame.
//!
//! An inline expansion leaves through `break` to its frame's label after storing the returned value
//! as the frame's result. A lambda body spliced inside the frame numbers its values separately, so a
//! return in it names the frame ([`IrExpr::SetFrameResult`]) rather than the result's value index.
//! The frame's result declaration records its value identity under the frame's label when it is
//! emitted; the first store activates that value's deferred JVM slot from whichever value domain
//! it runs in.
//!
//! A `Unit` frame has no result slot. Its labeled return is still a `break` of that frame, and the
//! break uses the frame's own loop exit. That exit is bound after the lambda's closing-brace `nop`.
//! Only the frame's synthetic trailing `break` keeps the fallthrough that enters the `nop`. A nested
//! lambda does not lend its exit to an outer return. A lambda body placed into its caller's code
//! (a coroutine's splice) has no method return to land after, so its frame exit stays in the body.

use super::*;

/// Results and closing-brace joins of the inline-return frames in the method being emitted.
#[derive(Default)]
pub(super) struct InlineReturnState {
    /// Deferred result `(value, type)` of each value-producing frame, by the frame's label.
    results: HashMap<String, (u32, Ty)>,
    /// Lambdas whose `Unit` frames defer their loop exits until after the closing brace, innermost
    /// last. Each names the frames it owns.
    braces: Vec<UnitLambdaBrace>,
    /// Trailing synthetic breaks of `Unit` frames whose bodies are being emitted, innermost last.
    /// The label is the fallthrough into that frame's closing brace, when the loop exit itself is
    /// bound after the brace.
    trailing: Vec<TrailingUnitReturn>,
    /// Lambda bodies being emitted, innermost last: whether each is a lambda method's body, which
    /// ends with the method's return, or a body placed into its caller's code, which ends with the
    /// value it leaves for the caller.
    lambda_bodies: Vec<LambdaBody>,
    /// The last value-producing frame loop's exit was bound where no code fell into it: only the
    /// frame's returns reach it, and each of those is the return kotlinc's inliner turns into a
    /// `nop; goto`.
    exit_reached_by_returns_only: bool,
    /// Stores of a spliced lambda's result into its frame, with the tail each one returns.
    lambda_return_stores: HashMap<u32, u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LambdaBody {
    /// The inliner turns the method's return into the closing-brace `nop`.
    Method,
    /// The body leaves its value where the caller reads it; it has no return of its own.
    Placed,
}

struct UnitLambdaBrace {
    frames: Vec<String>,
    /// Loop exits of `frames`, filled in when each frame loop is emitted and bound after the brace.
    ends: Vec<Label>,
    /// The loop exit is the instruction after this lambda method's own return. The return is what
    /// the inliner turns into the closing-brace `nop`, so the exit cannot be bound in the body.
    after_return: bool,
}

struct TrailingUnitReturn {
    frame: String,
    trailing: ExprId,
    fallthrough: Option<Label>,
}

impl InlineReturnState {
    pub(super) fn defer_lambda_return(&mut self, store: u32, returned: u32) {
        self.lambda_return_stores.insert(store, returned);
    }

    /// The tail whose lambda return `store` writes, once.
    pub(super) fn take_lambda_return(&mut self, store: u32) -> Option<u32> {
        self.lambda_return_stores.remove(&store)
    }

    pub(super) fn note_frame_exit(&mut self, reached_by_returns_only: bool) {
        self.exit_reached_by_returns_only = reached_by_returns_only;
    }

    pub(super) fn take_frame_exit_reached_by_returns_only(&mut self) -> bool {
        std::mem::take(&mut self.exit_reached_by_returns_only)
    }

    fn insert_result(&mut self, frame: String, value: u32, ty: Ty) {
        self.results.insert(frame, (value, ty));
    }

    fn result(&self, frame: &str) -> Option<(u32, Ty)> {
        self.results.get(frame).copied()
    }

    fn result_type(&self, value: u32) -> Option<Ty> {
        self.results
            .values()
            .find_map(|&(candidate, ty)| (candidate == value).then_some(ty))
    }

    fn result_values(&self) -> impl Iterator<Item = u32> + '_ {
        self.results.values().map(|&(value, _)| value)
    }

    fn push_brace(&mut self, frames: Vec<String>, after_return: bool) {
        self.braces.push(UnitLambdaBrace {
            frames,
            ends: Vec::new(),
            after_return,
        });
    }

    /// Remember `end` as a loop exit bound with the lambda that owns `frame`.
    fn note_end(&mut self, frame: &str, end: Label) -> bool {
        let Some(brace) = self
            .braces
            .iter_mut()
            .rev()
            .find(|brace| brace.frames.iter().any(|candidate| candidate == frame))
        else {
            return false;
        };
        brace.ends.push(end);
        true
    }

    fn brace_len(&self) -> usize {
        self.braces.len()
    }

    fn last_after_return(&self) -> bool {
        self.braces.last().is_some_and(|brace| brace.after_return)
    }

    fn last_return_ends(&self) -> Option<&[Label]> {
        self.braces
            .last()
            .filter(|brace| brace.after_return)
            .map(|brace| brace.ends.as_slice())
    }

    fn pop_brace(&mut self) -> Vec<Label> {
        self.braces
            .pop()
            .expect("a unit lambda brace was pushed")
            .ends
    }

    fn owns_frame(&self, frame: &str) -> bool {
        self.braces
            .iter()
            .rev()
            .any(|brace| brace.frames.iter().any(|candidate| candidate == frame))
    }

    fn enter_trailing(&mut self, frame: String, trailing: ExprId, fallthrough: Option<Label>) {
        self.trailing.push(TrailingUnitReturn {
            frame,
            trailing,
            fallthrough,
        });
    }

    fn leave_trailing(&mut self) {
        self.trailing
            .pop()
            .expect("a unit inline-return frame was entered");
    }

    /// The fallthrough into `frame`'s closing brace when `transfer` is that frame's trailing break.
    fn fallthrough_for(&self, frame: &str, transfer: ExprId) -> Option<(ExprId, Label)> {
        let trailing = self
            .trailing
            .iter()
            .rev()
            .find(|candidate| candidate.frame == frame)?;
        if trailing.trailing != transfer {
            return None;
        }
        trailing.fallthrough.map(|label| (trailing.trailing, label))
    }
}

/// The length of `getstatic kotlin/Unit.INSTANCE`.
const UNIT_INSTANCE_LOAD_LENGTH: usize = 3;

impl Emitter<'_> {
    /// Record the deferred result of an inline-return frame, when `declaration` declares one.
    pub(super) fn open_inline_return_frame(
        &mut self,
        declaration: ExprId,
        value: u32,
        ty: Ty,
    ) -> bool {
        if let Some(frame) = self.ir.inline_return_frames.get(&declaration) {
            self.inline_returns.insert_result(frame.clone(), value, ty);
            return true;
        }
        false
    }

    pub(super) fn inline_return_result(&self, frame: &str) -> Option<(u32, Ty)> {
        self.inline_returns.result(frame)
    }

    pub(super) fn has_inline_return_result(&self, frame: &str) -> bool {
        self.inline_returns.result(frame).is_some()
    }

    pub(super) fn inline_return_result_values(&self) -> HashSet<u32> {
        self.inline_returns.result_values().collect()
    }

    pub(super) fn inline_return_frame_result_type(&self, value: u32) -> Option<Ty> {
        self.inline_returns.result_type(value)
    }

    /// Emit `within` as a lambda body of `kind`.
    pub(super) fn in_lambda_body<R>(
        &mut self,
        kind: LambdaBody,
        within: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.inline_returns.lambda_bodies.push(kind);
        let result = within(self);
        self.inline_returns.lambda_bodies.pop();
        result
    }

    /// Whether a `Unit` frame closing with the innermost lambda body lands its early break after
    /// the body's return. A placed body has none: its frame's loop exit is bound in the body, where
    /// the trailing break joins it with the body's value still to come.
    pub(super) fn lambda_body_returns(&self) -> bool {
        self.inline_returns.lambda_bodies.last() != Some(&LambdaBody::Placed)
    }

    pub(super) fn unit_lambda_brace_depth(&self) -> usize {
        self.inline_returns.brace_len()
    }

    /// Remember that `frames` close with this lambda, so their loop exits bind after its brace.
    pub(super) fn open_unit_lambda_brace(&mut self, frames: Vec<String>) {
        if !frames.is_empty() {
            self.inline_returns.push_brace(frames, false);
        }
    }

    /// Like [`Self::open_unit_lambda_brace`], for a same-file lambda whose brace is its own return.
    pub(super) fn open_unit_lambda_return_brace(&mut self, frames: Vec<String>) {
        if !frames.is_empty() {
            self.inline_returns.push_brace(frames, true);
        }
    }

    /// The frame's loop exit stays unbound until this lambda's closing brace, when `frame` is one
    /// this lambda owns.
    pub(super) fn defer_unit_frame_loop_end(&mut self, frame: &str, end: Label) -> bool {
        self.inline_returns.note_end(frame, end)
    }

    /// Bind the loop exits this lambda deferred, in reverse order of opening.
    ///
    /// An exit that belongs after the lambda method's return stays open: the return has not been
    /// written yet.
    pub(super) fn bind_unit_lambda_braces(&mut self, depth: usize, code: &mut CodeBuilder) {
        while self.inline_returns.brace_len() > depth && !self.inline_returns.last_after_return() {
            for end in self.inline_returns.pop_brace() {
                self.bind(end, code);
            }
        }
    }

    /// Bind this builder's after-return loop exits, down to `depth`.
    ///
    /// An enclosing lambda's exit is left in place: its label belongs to that lambda's builder.
    /// Returns whether a bound exit is reachable, so the caller can give it an instruction.
    pub(super) fn bind_owned_unit_lambda_braces(
        &mut self,
        depth: usize,
        code: &mut CodeBuilder,
    ) -> bool {
        let mut landed = false;
        while self.inline_returns.brace_len() > depth {
            let Some(ends) = self.inline_returns.last_return_ends() else {
                break;
            };
            if ends.is_empty() || ends.iter().any(|end| !code.owns_label(*end)) {
                break;
            }
            for end in self.inline_returns.pop_brace() {
                self.bind(end, code);
                landed |= !code.is_dead();
            }
        }
        landed
    }

    pub(super) fn enter_unit_return_frame(
        &mut self,
        frame: String,
        trailing: ExprId,
        fallthrough: Option<Label>,
    ) {
        self.inline_returns
            .enter_trailing(frame, trailing, fallthrough);
    }

    pub(super) fn leave_unit_return_frame(&mut self) {
        self.inline_returns.leave_trailing();
    }

    pub(super) fn has_open_unit_lambda_brace(&self, frame: &str) -> bool {
        self.inline_returns.owns_frame(frame)
    }

    /// Where the synthetic trailing `break` of `frame` enters its closing brace.
    ///
    /// An earlier `break` of that frame is the labeled return. It keeps the loop exit resolved for
    /// the frame, which is bound after the brace.
    pub(super) fn unit_return_fallthrough(&self, transfer: ExprId, frame: &str) -> Option<Label> {
        let (trailing, fallthrough) = self.inline_returns.fallthrough_for(frame, transfer)?;
        match self.ir.expr(trailing) {
            IrExpr::Break {
                label: Some(found), ..
            } if found == frame => Some(fallthrough),
            _ => None,
        }
    }

    /// Claim the result slot of an inlined `return` whose value `code` has just left on the stack.
    pub(super) fn activate_stored_inline_return_result(
        &mut self,
        value: u32,
        ty: Ty,
        code: &CodeBuilder,
    ) -> u16 {
        let on_empty_stack = code.stack_height() == i32::from(slot_words(ty));
        self.activate_inline_return_frame_result(value, ty, on_empty_stack)
    }

    /// Claim a deferred result slot after the expression producing its first value has closed its
    /// nested local scopes. Ordinary locals already occupy their frame entry and keep their slot.
    ///
    /// `on_empty_stack` tells that nothing but the stored value is on the operand stack: kotlinc's
    /// inliner then leaves the returned value on the stack at the lambda's end label, and the
    /// optimizer folds the store away, so the result takes no slot a later local could use.
    pub(super) fn activate_inline_return_frame_result(
        &mut self,
        value: u32,
        ty: Ty,
        on_empty_stack: bool,
    ) -> u16 {
        if self.inline_return_frame_result_type(value).is_none() {
            return self.slots[&value].0;
        }
        let slot = self
            .frame
            .activate_deferred(super::frame_map::FrameKey::Value(value), on_empty_stack);
        self.slots.insert(value, (slot, ty));
        slot
    }

    /// The operand of an assignment, converted to the slot's type. A scalar the inline-return
    /// frame's erased result slot boxes is boxed inside the inlined lambda, as kotlinc's lambda
    /// returns it, so the lambda frame's closing line follows the box.
    pub(super) fn emit_adapted_assignment_operand(
        &mut self,
        value: ExprId,
        slot_ty: Ty,
        frame_result: bool,
        code: &mut CodeBuilder,
    ) {
        let owner =
            (frame_result && slot_ty.is_reference() && self.value_ty(value).is_jvm_scalar())
                .then(|| self.inline_result_coercion_owner(value, code.stack_height()))
                .flatten();
        let enclosing = self.inline_coercions.replace_pending(owner);
        let (source, keep_erased_invoke) = self.emit_assignment_operand(value, slot_ty, code);
        if !keep_erased_invoke {
            self.adapt_physical_operand_for(value, source, slot_ty, code);
        }
        if owner.is_some() && !self.finish_pending_inline_stack_coercion(code) && !code.is_dead() {
            self.run.set_emit_error(
                "an inline-result coercion did not reach its spliced lambda block".to_string(),
            );
        }
        self.inline_coercions.restore_pending(enclosing);
    }

    /// Whether the assignment `store` puts the `Unit` object itself into a slot of type `ty`: the
    /// stored value is, or an inlined block that ends in, the semantic `Unit` instance, which is one
    /// `getstatic` right before the store.
    fn stores_unit_instance(&self, store: ExprId, ty: Ty) -> bool {
        let IrExpr::SetValue { mut value, .. } = self.ir.exprs[store as usize] else {
            return false;
        };
        while let IrExpr::Block {
            value: Some(result),
            ..
        } = self.ir.exprs[value as usize]
        {
            value = result;
        }
        ty == Ty::obj("kotlin/Unit")
            && matches!(self.ir.exprs[value as usize], IrExpr::UnitInstance)
    }

    /// Store the value on the stack into `slot` for the assignment `store`, then write the lambda
    /// return it carries, if any.
    pub(super) fn store_frame_result(
        &mut self,
        store_expression: ExprId,
        ty: Ty,
        slot: u16,
        code: &mut CodeBuilder,
    ) {
        // The `Unit` object a suspend callee's frame stores is materialized right after the lambda
        // that produced it ends. kotlinc's lambda locals begin after that store, which keeps it:
        // a store no local covers or precedes is a temporary the optimizer drops.
        let materialized_at = self
            .stores_unit_instance(store_expression, ty)
            .then(|| code.bytes.len().checked_sub(UNIT_INSTANCE_LOAD_LENGTH))
            .flatten();
        store(ty, slot, code);
        if let Some(start) = materialized_at {
            let after = code.bytes.len() as u16;
            code.repeat_inline_frame_locals(
                (start as u16).saturating_sub(2)..=start as u16,
                after,
                1,
            );
            code.nop();
        }
        if let Some(returned) = self.inline_returns.take_lambda_return(store_expression) {
            self.mark_lambda_return(returned, code);
        }
    }

    /// Store `value` as the result of the enclosing inline-return frame `frame`.
    pub(super) fn emit_set_frame_result(
        &mut self,
        frame: &str,
        value: ExprId,
        code: &mut CodeBuilder,
    ) {
        let Some((result, ty)) = self.inline_return_result(frame) else {
            self.run.set_emit_error(
                "a nested return stores the result of a frame that was never declared".to_string(),
            );
            return;
        };
        self.emit_value(value, code);
        // Coerced to the result's type as a store in the frame's own body is.
        self.adapt_physical_operand_for(value, self.value_ty(value), ty, code);
        // A frame outside the lambda node being compiled receives the result from the node's
        // marked return.
        if !self.diverges(value) && self.leave_lambda_node_with_result(frame, code) {
            return;
        }
        let on_empty_stack = code.stack_height() == i32::from(slot_words(ty));
        let slot = self.activate_inline_return_frame_result(result, ty, on_empty_stack);
        store(ty, slot, code);
        self.unassigned_values.remove(&result);
    }
}
