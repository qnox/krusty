//! Install the admitted secondary constructors of a same-library class.

use super::super::super::same_library_class::{
    LocalBody, LocalConstructor, LocalInstanceInitialization, LocalMemberFields,
    LocalSecondaryInitialize, PreparedLocalClass, SecondaryDelegation,
};
use super::super::class_construction::{materialized_secondary, secondary_initializer};
use super::*;
use crate::fx_hash::HashMap;
use crate::ir::{ClassId, CtorDelegateTarget, IrConstructorAccess, IrConstructorTarget};

impl<'s> Linker<'_, 's> {
    pub(super) fn install_local_secondaries(
        &mut self,
        ir: &mut IrFile,
        class: ClassId,
        prepared: &mut PreparedLocalClass<'s>,
        superclasses: Vec<Option<LinkedSuperclass>>,
    ) -> Result<HashMap<KlibIrSignature, LocalConstructor>, KlibBodyDeclineReason> {
        let mut constructors = HashMap::default();
        let secondaries = std::mem::take(&mut prepared.secondaries);
        for (secondary, superclass) in secondaries.into_iter().zip(superclasses) {
            let (function, run) =
                secondary_initializer(ir, class, prepared.self_type, &secondary.header);
            let (delegate, initialization) = match secondary.delegation {
                SecondaryDelegation::This {
                    target,
                    target_params,
                } => (
                    CtorDelegateTarget::This {
                        target_params,
                        target,
                        default_masks: Vec::new(),
                    },
                    None,
                ),
                SecondaryDelegation::Super(_) => {
                    let (owner, target_params, target) = match superclass {
                        Some((owner, target_params, Some(target), _)) => {
                            (owner, target_params, target)
                        }
                        Some((_, _, None, _)) => {
                            return Err(KlibBodyDeclineReason::SignatureMismatch(
                                "a delegation to a superclass names no selected constructor"
                                    .to_owned(),
                            ))
                        }
                        None => (
                            crate::types::wk::any(),
                            Vec::new(),
                            IrConstructorTarget {
                                ordinal: 0,
                                access: IrConstructorAccess::Unrestricted,
                            },
                        ),
                    };
                    (
                        CtorDelegateTarget::Super {
                            owner,
                            target_params,
                            target,
                            default_masks: Vec::new(),
                        },
                        Some(LocalInstanceInitialization {
                            receiver_symbol: prepared.receiver_symbol,
                            fields: prepared.stored.clone(),
                            steps: prepared.steps.clone(),
                        }),
                    )
                }
            };
            let secondaries = &mut ir.classes[class as usize].secondary_ctors;
            let index = secondaries.len();
            secondaries.push(materialized_secondary(
                secondary.function,
                prepared.outer.is_some(),
                &secondary.header,
                delegate,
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
                    temporaries: secondary.temporaries,
                    arguments: secondary.arguments,
                    initialization,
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
        Ok(constructors)
    }
}

/// A superclass constructor a delegation reaches: its class, its parameters, and its place among
/// that class's constructors when this unit lays the class out, or else the dependency constructor
/// of a class the target lays out itself.
pub(super) type LinkedSuperclass = (
    crate::types::TypeName,
    Vec<crate::types::Ty>,
    Option<IrConstructorTarget>,
    Option<crate::fir::ExternalCallableId>,
);
