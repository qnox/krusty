//! The rewrites of the calls the Native target realizes itself, run in order over an emitted file.

use krusty::backend::target_calls::TargetCallFacts;
use krusty::backend::CommonIrPreparationError;
use krusty::ir::IrFile;

/// Every rewrite of the calls this target realizes itself: `typeOf` as a companion read,
/// `KType.arguments` as a projection list built from a `typeOf` object's arrays, a C call that
/// passes or returns a struct by value as the C ABI's struct convention, and a call of a C
/// function pointer as an indirect C call.
pub fn realize_target_calls(
    ir: &mut IrFile,
    facts: &TargetCallFacts<'_>,
) -> Result<(), CommonIrPreparationError> {
    super::interop_type_of::realize(ir, facts)
        .and_then(|()| super::ktype_arguments::realize(ir, facts))
        .and_then(|()| super::values_ref_calls::realize(ir, facts))
        .and_then(|()| super::foreign_struct_calls::realize(ir, facts))
        .and_then(|()| super::indirect_c_calls::realize(ir, facts))
        .map_err(CommonIrPreparationError::Invariant)
}
