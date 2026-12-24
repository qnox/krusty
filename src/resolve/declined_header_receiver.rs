//! The receiver a declined extension header keeps, so a call can still resolve against it.

use crate::fir::{DeclarationId, ResolvedTy};
use crate::fx_hash::HashMap;
use crate::resolve::classifier_capture_types::semantic_type_with_classifier_captures;
use crate::resolve::SymbolTable;
use crate::types::Ty;

pub(in crate::resolve) fn keep_extension_receiver(
    table: &SymbolTable,
    receivers: &mut HashMap<DeclarationId, ResolvedTy>,
    declaration: DeclarationId,
    receiver: Option<Ty>,
) {
    let Some(receiver) = receiver else { return };
    let receiver = semantic_type_with_classifier_captures(table, receiver);
    if let Ok(receiver) = ResolvedTy::new(receiver) {
        receivers.insert(declaration, receiver);
    }
}

macro_rules! decline_header {
    ($table:expr, $receivers:expr, $failed:expr, $stub:expr, $receiver:expr) => {{
        $crate::resolve::declined_header_receiver::keep_extension_receiver(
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
