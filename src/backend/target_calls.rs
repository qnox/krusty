//! The calls a target realizes itself in an emitted file's IR, and the facts it is handed to do so.
//!
//! The target never reaches back into the semantic provider: the common preparation resolves,
//! before the handoff, which external callees are the declarations the target realizes, and the
//! target's rewrite works from those identities and the checked classifier facts alone.

use super::{BackendClassifierSource, DependencyCallableSignature};
use crate::fir::ExternalCallableId;
use crate::fx_hash::HashSet;
use crate::ir::{Callee, IrExpr, IrFile};
use crate::libraries::SemanticPlatform;
use crate::types::TypeName;

/// What a target's call rewrite is given.
pub struct TargetCallFacts<'a> {
    /// The external callees of the file that are exactly `kotlinx.cinterop.typeOf`.
    pub type_of_targets: &'a [ExternalCallableId],
    pub classifiers: &'a dyn BackendClassifierSource,
}

/// A target's rewrite of the calls it realizes itself in an emitted file's IR. An `Err` is a
/// diagnostic of the program, not a compiler invariant.
pub type TargetCallRealization = fn(&mut IrFile, &TargetCallFacts<'_>) -> Result<(), String>;

/// The objects a target's rewritten calls read once their type arguments are the classes given:
/// what the dependency closure roots for them.
pub type TargetBoundObjects = fn(&dyn BackendClassifierSource, &[TypeName]) -> Vec<TypeName>;

/// What a target does with the calls it realizes itself: the rewrite of an emitted file's IR, and
/// the objects its rewritten calls read.
#[derive(Clone, Copy)]
pub struct TargetCalls {
    pub realize: TargetCallRealization,
    pub bound_objects: TargetBoundObjects,
}

/// Whether `realization` is exactly `kotlinx.cinterop.typeOf`.
pub fn is_type_of(realization: &crate::libraries::ExternalCallableRealization) -> bool {
    realization.declaration_owner.is_some_and(|owner| {
        DependencyCallableSignature {
            owner,
            name: &realization.callable.name,
            kind: realization.kind,
            parameters: &realization.callable.params,
            result: realization.callable.ret,
            declaration: realization.declaration_signature.as_ref(),
        }
        .is_cvariable_type_of()
    })
}

/// The external callees `ir` calls that are exactly `kotlinx.cinterop.typeOf`.
pub fn type_of_targets(ir: &IrFile, provider: &dyn SemanticPlatform) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Call { callee, .. } = expression else {
            continue;
        };
        let Callee::External { target, .. } = &**callee else {
            continue;
        };
        if !seen.insert(*target) {
            continue;
        }
        if provider
            .external_callable(*target)
            .is_some_and(|realization| is_type_of(&realization))
        {
            targets.push(*target);
        }
    }
    targets
}
