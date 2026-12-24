//! The access bridges and static accessors a file needs, planned before emission.

use super::{access_bridges, static_accessors};
use krusty::backend::BackendClassifierSource;
use krusty::ir::IrFile;

/// What the plan reads besides the IR.
pub(crate) struct AccessPlanFacts<'a> {
    pub(crate) signature_symbols: &'a dyn BackendClassifierSource,
    pub(crate) property_realizations: &'a crate::property_realizations::PropertyRealizations,
    pub(crate) property_reference_realizations:
        &'a crate::property_references::PropertyReferenceRealizations,
    pub(crate) local_delegate_access: &'a crate::local_delegate_accessors::HelperAccess,
    pub(crate) generated_members: &'a crate::generated_members::GeneratedMembers,
}

/// The private and protected member bridges, and every static accessor the file may need. Each
/// emission pass selects the accessors of the lambda implementations it writes.
pub(crate) struct AccessPlan {
    pub(super) members: access_bridges::MemberAccessBridges,
    pub(super) candidates: static_accessors::StaticAccessorPlan,
}

impl AccessPlan {
    pub(crate) fn compute(
        ir: &IrFile,
        facade: &str,
        jvm_default: super::JvmDefaultMode,
        facts: &AccessPlanFacts,
    ) -> Self {
        let class_member_fids = super::class_member_function_ids(ir, facts.generated_members);
        let contexts = static_accessors::emission_contexts(ir, &class_member_fids);
        let members = access_bridges::plan_member_bridges(
            ir,
            facade,
            jvm_default,
            facts.property_realizations,
            &contexts,
        );
        let candidates =
            static_accessors::plan_candidates(ir, facts, &members, &contexts, &class_member_fids);
        Self {
            members,
            candidates,
        }
    }
}
