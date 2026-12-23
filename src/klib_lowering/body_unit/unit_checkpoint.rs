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
        unit.file_private_identities
            .retain(|function, _| *function < first);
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
        unit.statics.retain(|_, entry| {
            (entry.index as usize) < unit.ir.statics.len()
                && entry.reader < first
                && entry.writer.is_none_or(|writer| writer < first)
        });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::IrFunction;
    use crate::libraries::KlibDependencyCallable;
    use crate::metadata::id_signature::KlibDeclarationSignature;
    use crate::types::Ty;

    fn declared_function() -> IrFunction {
        IrFunction {
            name: "f".to_owned(),
            param_checks: Vec::new(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
        }
    }

    fn file_local(slot: u32) -> KlibDependencyCallable {
        KlibDependencyCallable {
            module: "demo".to_owned(),
            declaration: KlibDeclarationSignature::FileLocal { file: 0, slot },
        }
    }

    /// A declined lowering hands its function ids back, so the identity a file-private function
    /// was linked from must not outlive the function it named: a reused id would otherwise sign
    /// another declaration's formals onto a reference that records no identity of its own.
    #[test]
    fn restore_prunes_the_identities_of_functions_the_lowering_declared() {
        let mut unit = DependencyBodyUnit::default();
        let kept = unit.ir.add_fun(declared_function());
        unit.file_private_identities.insert(kept, file_local(1));
        let checkpoint = UnitCheckpoint::of(&unit);
        let declined = unit.ir.add_fun(declared_function());
        unit.file_private_identities.insert(declined, file_local(2));

        checkpoint.restore(&mut unit);

        assert_eq!(unit.file_private_identities.len(), 1);
        assert_eq!(
            unit.file_private_identities.get(&kept),
            Some(&file_local(1))
        );
        assert_eq!(unit.ir.add_fun(declared_function()), declined);
        assert!(!unit.file_private_identities.contains_key(&declined));
    }
}
