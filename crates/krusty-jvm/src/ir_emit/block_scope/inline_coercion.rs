//! Deferred representation coercion state shared across copied inline blocks.

use krusty::fx_hash::HashMap;

use super::super::frame_map::TempSlot;
use super::super::Ty;

#[derive(Clone, Copy)]
pub(in super::super) struct PendingPreCloseCopiedResult {
    pub(in super::super) invocation: u32,
    pub(in super::super) ret: Ty,
}

/// Deferred representation adaptations owned by copied inline block emission.
///
/// The erased producer runs while the copied frame is open, while narrowing and the closing
/// FixStack marker wait until that frame's debug locals have closed.
#[derive(Default)]
pub(in super::super) struct InlineCoercionState {
    /// An erased copied result whose safe-call selector owns adaptation, but whose trailing
    /// spliced lambda must perform it before closing its locals and inline frame.
    pub(in super::super) pre_close: Option<PendingPreCloseCopiedResult>,
    deferred: HashMap<krusty::ir::ExprId, Option<Ty>>,
    pending: Option<PendingInlineStackCoercion>,
}

impl InlineCoercionState {
    pub(in super::super) fn begin_deferred(&mut self, expression: krusty::ir::ExprId) -> bool {
        if self.deferred.contains_key(&expression) {
            return false;
        }
        self.deferred.insert(expression, None);
        true
    }

    pub(in super::super) fn is_deferred(&self, expression: krusty::ir::ExprId) -> bool {
        self.deferred.contains_key(&expression)
    }

    pub(in super::super) fn record_deferred_result(
        &mut self,
        expression: krusty::ir::ExprId,
        physical: Ty,
    ) {
        *self
            .deferred
            .get_mut(&expression)
            .expect("a deferred inline coercion remains registered while it emits") =
            Some(physical);
    }

    pub(in super::super) fn finish_deferred(
        &mut self,
        expression: krusty::ir::ExprId,
    ) -> Option<Ty> {
        self.deferred.remove(&expression).flatten()
    }

    pub(in super::super) fn replace_pending(
        &mut self,
        block: Option<InlineResultCoercionOwner>,
    ) -> Option<PendingInlineStackCoercion> {
        std::mem::replace(
            &mut self.pending,
            block.map(PendingInlineStackCoercion::new),
        )
    }

    pub(in super::super) fn defer_mark_after_inlined_call(&mut self, block: u32) -> bool {
        let Some(pending) = self
            .pending_for(block)
            .filter(|pending| pending.closes_spliced_frame)
        else {
            return false;
        };
        pending.marks_after_inlined_call = true;
        true
    }

    pub(in super::super) fn note_call_line_restored(&mut self) {
        if let Some(pending) = self.pending.as_mut() {
            pending.restored_call_line = true;
        }
    }

    pub(in super::super) fn restore_pending(
        &mut self,
        pending: Option<PendingInlineStackCoercion>,
    ) {
        self.pending = pending;
    }

    pub(super) fn pending_for(&mut self, block: u32) -> Option<&mut PendingInlineStackCoercion> {
        self.pending
            .as_mut()
            .filter(|pending| pending.block == block)
    }

    pub(super) fn take_pending(&mut self) -> Option<PendingInlineStackCoercion> {
        self.pending.take()
    }
}

pub(in super::super) struct PendingInlineStackCoercion {
    pub(super) block: u32,
    /// Whether the coercion also stays inside the block's inline-stack bracket. Otherwise it
    /// defers only the spliced lambda frame's closing line.
    pub(super) brackets_stack: bool,
    pub(super) saved: Option<i32>,
    pub(super) reserved: Option<Vec<TempSlot>>,
    pub(super) closes_spliced_frame: bool,
    /// The block already wrote its lambda's return (`return_from_spliced_lambda`).
    pub(super) lambda_returned: bool,
    /// `mark_after_inlined_call` reached `block` before its deferred coercion finished closing it.
    pub(super) marks_after_inlined_call: bool,
    /// The coercion wrote the call's line back ahead of its cast, which is the entry the frame's
    /// closing mark would otherwise add.
    pub(super) restored_call_line: bool,
}

impl PendingInlineStackCoercion {
    fn new(block: InlineResultCoercionOwner) -> Self {
        let (block, brackets_stack) = match block {
            InlineResultCoercionOwner::StackBracket(block) => (block, true),
            InlineResultCoercionOwner::LambdaFrame(block) => (block, false),
        };
        Self {
            block,
            brackets_stack,
            saved: None,
            reserved: None,
            closes_spliced_frame: false,
            lambda_returned: false,
            marks_after_inlined_call: false,
            restored_call_line: false,
        }
    }

    /// Whether the owning block leaves its spliced lambda frame for the coercion to close.
    pub(super) fn defers_frame_close(&self) -> bool {
        self.saved.is_some() || !self.brackets_stack
    }
}

/// The block whose result an implicit coercion adapts before that block's spliced lambda frame
/// closes. kotlinc inlines a lambda body as a method of its own, so the conversion of its result
/// follows the lambda's locals but precedes the frame's closing line.
#[derive(Clone, Copy)]
pub(in super::super) enum InlineResultCoercionOwner {
    /// A copied block whose caller operands stay normalized until the coercion is done.
    StackBracket(u32),
    /// A block opening a spliced lambda frame with no caller operands to normalize.
    LambdaFrame(u32),
}

#[cfg(test)]
mod tests {
    use super::{InlineCoercionState, InlineResultCoercionOwner};

    #[test]
    fn deferred_inline_coercion_delays_post_inline_line_mark_until_frame_closes() {
        let mut state = InlineCoercionState::default();
        assert!(!state.defer_mark_after_inlined_call(42));

        let _ = state.replace_pending(Some(InlineResultCoercionOwner::LambdaFrame(42)));
        // Before `closes_spliced_frame` is set by `emit_value_block`, nothing is deferred.
        assert!(!state.defer_mark_after_inlined_call(42));

        state
            .pending_for(42)
            .expect("pending owner")
            .closes_spliced_frame = true;
        assert!(!state.defer_mark_after_inlined_call(99));
        assert!(state.defer_mark_after_inlined_call(42));
        assert!(
            state
                .take_pending()
                .expect("pending owner")
                .marks_after_inlined_call
        );
    }
}
