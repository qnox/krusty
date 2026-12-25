//! The rewrites of the calls the Native target realizes itself, run in order over an emitted file.

use krusty::backend::target_calls::TargetCallFacts;
use krusty::ir::IrFile;

/// Every rewrite of the calls this target realizes itself.
pub(super) fn realize(ir: &mut IrFile, facts: &TargetCallFacts<'_>) -> Result<(), String> {
    super::interop_type_of::realize(ir, facts)?;
    super::foreign_struct_calls::realize(ir, facts)?;
    super::indirect_c_calls::realize(ir, facts)
}
