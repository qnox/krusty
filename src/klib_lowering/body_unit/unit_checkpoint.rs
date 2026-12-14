//! Restore the dependency support unit after a declined lowering.

use super::super::lowering_checkpoint::LoweringCheckpoint;
use super::DependencyBodyUnit;

/// What a unit held before a lowering began: its IR ([`LoweringCheckpoint`]) and the identities
/// joined to the functions that IR declares.
pub(super) struct UnitCheckpoint(LoweringCheckpoint);

impl UnitCheckpoint {
    pub(super) fn of(unit: &DependencyBodyUnit) -> Self {
        Self(LoweringCheckpoint::of(&unit.ir))
    }

    pub(super) fn restore(self, unit: &mut DependencyBodyUnit) {
        let first = self.0.restore(&mut unit.ir);
        unit.functions.retain(|_, function| *function < first);
        // A constructor this lowering declared published its identity, even when it joined a
        // class materialized before.
        let constructors = &unit.constructors;
        unit.classes.retain(|identity, class| {
            (*class as usize) < unit.ir.classes.len()
                && constructors
                    .get(identity)
                    .is_none_or(|constructor| constructor.initializer < first)
        });
        let classes = &unit.classes;
        unit.constructors.retain(|identity, constructor| {
            constructor.initializer < first && classes.contains_key(identity)
        });
        let functions = &unit.functions;
        unit.authenticated_singleton_dispatches
            .retain(|identity, _| functions.contains_key(identity));
        unit.authenticated_singleton_classifiers
            .retain(|identity, _| functions.contains_key(identity));
        unit.private_members
            .retain(|identity, _| functions.contains_key(identity));
        unit.default_forwarders
            .retain(|_, function| *function < first);
        unit.member_receivers
            .retain(|identity, _| functions.contains_key(identity));
        unit.local_classes
            .retain(|_, class| (class.class as usize) < unit.ir.classes.len());
        unit.local_functions
            .retain(|_, function| (function.function as usize) < unit.ir.functions.len());
        unit.statics
            .retain(|_, index| (*index as usize) < unit.ir.statics.len());
        unit.file_initializations
            .retain(|_, function| *function < first);
        unit.ir
            .dependency_file_initializers
            .retain(|function| *function < first);
        unit.initialized_functions
            .retain(|function| *function < first);
        unit.ir.function_overrides.retain(|owner, _| {
            unit.ir
                .classes
                .iter()
                .any(|class| class.fq_name_id() == *owner)
        });
    }
}
