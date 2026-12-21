//! Compact declaration-order rule for eager top-level property reads during Pass-1 solving.

use super::super::header::{
    DeclarationFlags, DeclarationId, DeclarationKind, StreamedHeaderModule,
};
use super::InferredSignatureKind;
use crate::fx_hash::HashMap;

/// Tracks active non-inlined deferred bodies per enclosing declaration while evaluating compact
/// signature expressions. Eager forward-reference checks are suspended whenever depth > 0.
#[derive(Default)]
pub struct DeferredBodyDepth(HashMap<DeclarationId, u32>);

impl DeferredBodyDepth {
    pub fn enter(&mut self, declaration: DeclarationId) {
        *self.0.entry(declaration).or_insert(0) += 1;
    }

    pub fn exit(&mut self, declaration: DeclarationId) {
        if let Some(depth) = self.0.get_mut(&declaration) {
            if *depth <= 1 {
                self.0.remove(&declaration);
            } else {
                *depth -= 1;
            }
        }
    }

    pub fn is_deferred(&self, declaration: DeclarationId) -> bool {
        self.0.get(&declaration).is_some_and(|&depth| depth > 0)
    }
}

/// Returns whether evaluating `from`'s eager initializer expression directly reads a later
/// top-level backing-stored property `target` in the same source file.
///
/// Kotlinc rejects same-file forward reads of initializer/delegate/explicit-backing-field
/// properties (`val a = b; val b = 1`) from top-level initializer expressions unless `target` is
/// `const` or computed by a getter without a backing field (`val b get() = 1`, `lateinit var b`).
pub fn is_eager_top_level_forward_read(
    headers: &StreamedHeaderModule,
    source_orders: &HashMap<DeclarationId, u32>,
    from: DeclarationId,
    target: DeclarationId,
) -> bool {
    let (Some(source_stub), Some(target_stub)) = (headers.stub(from), headers.stub(target)) else {
        return false;
    };
    if source_stub.source != target_stub.source {
        return false;
    }
    let Some((source_order, target_order)) =
        source_orders.get(&from).zip(source_orders.get(&target))
    else {
        return false;
    };
    if source_order >= target_order {
        return false;
    }
    if !headers
        .declarations
        .anchor(from)
        .is_some_and(|anchor| anchor.owner.is_none())
        || !headers
            .declarations
            .anchor(target)
            .is_some_and(|anchor| anchor.owner.is_none())
    {
        return false;
    }
    if !matches!(
        source_stub.signature_inference,
        Some(
            InferredSignatureKind::PropertyInitializer
                | InferredSignatureKind::BackingFieldInitializer
                | InferredSignatureKind::DelegatedProperty
        )
    ) {
        return false;
    }
    target_stub.kind == DeclarationKind::Property
        && !target_stub.flags.has(DeclarationFlags::CONST)
        && (target_stub.flags.has(DeclarationFlags::HAS_INITIALIZER)
            || target_stub.flags.has(DeclarationFlags::DELEGATED)
            || target_stub
                .flags
                .has(DeclarationFlags::EXPLICIT_BACKING_FIELD))
}
