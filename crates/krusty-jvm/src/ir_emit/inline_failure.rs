//! The inline-lowering failure of an emit run: its reason and the call it happened in.
//!
//! The reason is a stable public category (it reaches CLI diagnostics and survey buckets), so the
//! concrete callee is kept as the call's expression id and formatted only when the failure is
//! reported.

use std::cell::{Cell, RefCell};

use krusty::ir::{Callee, ExprId, IrExpr, IrFile};

#[derive(Default)]
pub(crate) struct InlineFailure {
    /// The reason an inline splice failed during emission, else `None`.
    reason: RefCell<Option<String>>,
    /// The call whose inline lowering is running.
    current: Cell<Option<ExprId>>,
    /// The call that was being inlined when the failure was recorded.
    site: Cell<Option<ExprId>>,
    /// What the inliner reported, when the category alone does not say why.
    detail: RefCell<Option<String>>,
    /// The inliner's report for the failure about to be recorded; [`Self::record`] and
    /// [`Self::record_at`] take it, so a later failure never prints an earlier one's detail.
    pending_detail: RefCell<Option<String>>,
}

impl InlineFailure {
    pub(crate) fn reason(&self) -> Option<String> {
        self.reason.borrow().clone()
    }

    pub(crate) fn is_set(&self) -> bool {
        self.reason.borrow().is_some()
    }

    pub(crate) fn clear(&self) {
        *self.reason.borrow_mut() = None;
        *self.detail.borrow_mut() = None;
        *self.pending_detail.borrow_mut() = None;
        self.site.set(None);
    }

    /// Keep what the inliner reported for the failure that is recorded next.
    pub(crate) fn record_detail(&self, detail: String) {
        *self.pending_detail.borrow_mut() = Some(detail);
    }

    pub(crate) fn detail(&self) -> Option<String> {
        self.detail.borrow().clone()
    }

    /// Record a failure inside the running call's inline lowering.
    pub(crate) fn record(&self, reason: &'static str) {
        *self.reason.borrow_mut() = Some(reason.to_string());
        *self.detail.borrow_mut() = self.pending_detail.borrow_mut().take();
        self.site.set(self.current.get());
    }

    /// Record a failure that belongs to `call`, outside that call's inline lowering.
    pub(crate) fn record_at(&self, call: ExprId, reason: &'static str) {
        *self.reason.borrow_mut() = Some(reason.to_string());
        *self.detail.borrow_mut() = self.pending_detail.borrow_mut().take();
        self.site.set(Some(call));
    }

    /// Note the running call for an emit error raised while no inline failure is recorded.
    pub(crate) fn note_site_for_emit_error(&self) {
        if !self.is_set() {
            self.site.set(self.current.get());
        }
    }

    /// Make `call` the running call; the result restores the enclosing one through [`Self::leave`].
    pub(crate) fn enter(&self, call: ExprId) -> Option<ExprId> {
        self.current.replace(Some(call))
    }

    pub(crate) fn leave(&self, enclosing: Option<ExprId>) {
        self.current.set(enclosing);
    }

    pub(crate) fn site(&self) -> Option<ExprId> {
        self.site.get()
    }
}

/// The owner, name and descriptor of the static callee of call `call`, for a diagnostic.
pub(crate) fn call_identity(ir: &IrFile, call: ExprId) -> Option<String> {
    let IrExpr::Call { callee, .. } = &ir.exprs[call as usize] else {
        return None;
    };
    let Callee::Static {
        owner,
        name,
        descriptor,
        ..
    } = &**callee
    else {
        return None;
    };
    Some(format!("{}.{name}{descriptor}", owner.render()))
}

/// The diagnostic for a failed emission: `message`, then the failing call's callee and the
/// inliner's own `detail` on following lines (survey buckets read the first line, so they stay
/// stable), at the call's source offset. A failure outside any call's inline lowering has offset 0
/// and no callee line.
pub(crate) fn diagnostic(
    ir: &IrFile,
    site: Option<ExprId>,
    detail: Option<&str>,
    message: &str,
) -> (u32, String) {
    let offset = site
        .and_then(|call| ir.start_offset(call))
        .unwrap_or_default();
    let mut text = message.to_owned();
    if let Some(callee) = site.and_then(|call| call_identity(ir, call)) {
        text.push_str(&format!("\n  while inlining {callee}"));
    }
    if let Some(detail) = detail {
        text.push_str(&format!("\n  inliner: {detail}"));
    }
    (offset, text)
}
