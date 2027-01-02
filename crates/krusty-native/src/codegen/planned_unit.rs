//! What planning one support unit decided, which lowering that unit consumes read-only.

use super::{lower, DependencyExportDefinition};
use crate::classes::ClassModel;
use crate::dependency_references::DependencyProperty;

/// What planning one unit decided, which lowering the same unit consumes read-only.
pub(super) struct PlannedUnit {
    pub(super) properties: krusty::fx_hash::HashMap<krusty::ir::ExprId, DependencyProperty>,
    pub(super) value_classes: krusty::backend::value_classes::ValueClassInventory,
    pub(super) dependency_exports:
        std::collections::BTreeMap<krusty::ir::FunId, DependencyExportDefinition>,
    pub(super) instance_reads:
        krusty::fx_hash::HashMap<krusty::backend::instance_links::InstanceEntry, String>,
    /// The slot symbol of each object another unit reads, by the object.
    pub(super) singleton_slot_exports: krusty::fx_hash::HashMap<krusty::types::TypeName, String>,
    pub(super) dependency_interface_numbers: lower::ModuleInterfaceNumbers,
    pub(super) class_model: ClassModel,
    pub(super) class_slots: krusty::fx_hash::HashMap<
        krusty::ir::ClassId,
        krusty::backend::class_tables::module_slots::PublishedClassSlots,
    >,
    pub(super) extended: krusty::fx_hash::HashSet<krusty::ir::ClassId>,
    /// The module's slot plan while the units this one selects are lowered, which replace the
    /// state's; `Some` where the plan was made ahead of the unit's lowering.
    pub(super) parked_slot_plan: Option<(
        String,
        krusty::backend::class_tables::module_slots::ModuleSlotPlan,
    )>,
}
