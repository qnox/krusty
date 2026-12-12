//! Install the admitted secondary constructors of a same-library class.

use super::super::super::same_library_class::{
    LocalBody, LocalConstructor, LocalMemberFields, LocalSecondaryInitialize, PreparedLocalClass,
};
use super::super::class_construction::{materialized_secondary, secondary_initializer};
use super::*;
use crate::fx_hash::HashMap;
use crate::ir::{ClassId, CtorDelegateTarget};

impl<'s> Linker<'_, 's> {
    pub(super) fn install_local_secondaries(
        &mut self,
        ir: &mut IrFile,
        class: ClassId,
        prepared: &mut PreparedLocalClass<'s>,
    ) -> HashMap<KlibIrSignature, LocalConstructor> {
        let mut constructors = HashMap::default();
        for secondary in std::mem::take(&mut prepared.secondaries) {
            let (function, run) =
                secondary_initializer(ir, class, prepared.self_type, &secondary.header);
            let secondaries = &mut ir.classes[class as usize].secondary_ctors;
            let index = secondaries.len();
            secondaries.push(materialized_secondary(
                secondary.function,
                prepared.outer.is_some(),
                &secondary.header,
                CtorDelegateTarget::This {
                    target_params: secondary.target_params,
                    target: secondary.target,
                    default_masks: Vec::new(),
                },
                run,
            ));
            self.pending.push_back(PendingBody {
                identity: self.active_identity.clone(),
                arena: prepared.arena,
                symbol: &secondary.function.base.symbol,
                statements: secondary.statements,
                header: secondary.header,
                function,
                initialization: None,
                value_member: None,
                local_body: Some(LocalBody::Secondary(LocalSecondaryInitialize {
                    fields: LocalMemberFields {
                        class,
                        declaring: prepared.declaring,
                        receiver: prepared.self_type,
                        fields: prepared.stored.clone(),
                        properties: prepared.properties.clone(),
                        outer: prepared.outer,
                        value: prepared.value,
                        enclosing: prepared.enclosing.and_then(
                            |(classifier, declaration, receiver)| {
                                super::super::super::body_lowering::EnclosingStorage::of(
                                    ir,
                                    classifier,
                                    declaration,
                                    receiver,
                                )
                            },
                        ),
                    },
                    index,
                    arguments: secondary.arguments,
                })),
                static_initialization: None,
                constructor_instance: None,
                abstract_slot: false,
            });
            constructors.insert(
                secondary.function.base.symbol.signature.clone(),
                secondary.constructor,
            );
        }
        constructors
    }
}
