//! An extension receiver that resolved stays on a header whose signature did not.
//!
//! The result or a parameter may be unpublishable while the receiver resolved. The failed
//! callable is still an extension; dropping the receiver makes every call look unresolved.

use crate::fir::{DeclarationId, ResolvedTy};
use crate::fx_hash::HashMap;
use crate::types::Ty;

use super::super::classifier_capture_types::semantic_type_with_classifier_captures;
use super::SymbolTable;

/// Record `receiver` for `declaration` when it can be published.
pub(super) fn keep(
    table: &SymbolTable,
    receivers: &mut HashMap<DeclarationId, ResolvedTy>,
    declaration: DeclarationId,
    receiver: Option<Ty>,
) {
    let Some(receiver) = receiver else {
        return;
    };
    let receiver = semantic_type_with_classifier_captures(table, receiver);
    if let Ok(receiver) = ResolvedTy::new(receiver) {
        receivers.insert(declaration, receiver);
    }
}

/// Decline `stub` and keep its extension receiver, then leave the signature loop.
macro_rules! decline_header {
    ($table:expr, $receivers:expr, $failed:expr, $stub:expr, $receiver:expr) => {{
        $crate::resolve::streaming_signature_bridge::failed_extension_receiver::keep(
            $table,
            &mut $receivers,
            $stub.id,
            $receiver,
        );
        $failed.push($stub.id);
        continue;
    }};
}
pub(super) use decline_header;
