//! Declaration-time validity rules for `tailrec` members.

use crate::ast::ClassDecl;
use crate::diag::{names, DiagSink};
use crate::kotlin_version::{KotlinVersion, ReferenceProfile};

/// Reject `tailrec` on a member that is abstract or can still be overridden.
///
/// The modifier promises a loop, which is only sound when the self-call cannot dispatch somewhere
/// else. Overridability belongs to the member and its owner: a bare `override` remains open, but it
/// cannot be overridden further when its containing class is final.
pub(super) fn check_members(diags: &mut DiagSink, class: &ClassDecl, reference: ReferenceProfile) {
    if !(class.is_open() || class.is_abstract() || class.is_interface()) {
        return;
    }
    let message = if reference.at_least(KotlinVersion::V2_5_0) {
        "Tailrec is prohibited on open and abstract members."
    } else {
        "Tailrec is prohibited on open members."
    };
    for method in &class.methods {
        if method.is_tailrec() && (method.is_open() || method.is_abstract()) {
            let span = method.tailrec_span.unwrap_or(method.signature_span);
            diags.error_named(span, names::TAILREC_ON_VIRTUAL_MEMBER_ERROR, message);
        }
    }
}
