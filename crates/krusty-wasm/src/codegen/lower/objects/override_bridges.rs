//! The bodies of the representation bridges a class table holds (see `Slot::Bridge`,
//! `Slot::AccessorBridge`, and `Slot::FunctionBridge`): a function of the erased or overridden
//! member's signature that converts each operand to the implementation's carrier, forwards
//! through the implementation's own slot, and converts the result back.
//!
//! Forwarding by dispatch rather than by calling the override is what keeps a further override
//! reachable through the base: that subclass replaces the target slot, not the bridge.

use krusty::ir::function_bridge_parameters::BridgeArgumentCheck;
use krusty::types::Ty;

use super::super::super::super::encode::{BlockType, Function, HeapType, Module};
use super::super::super::super::objects::slot_field;
use super::super::super::super::runtime::Runtime;
use super::super::super::classes::{BridgedMember, FileClasses, OverrideBridge};
use super::super::super::interface_members::operand_accessor_types;
use super::{Body, FileContext, Unsupported};

pub(super) fn define_override_bridges(
    context: &FileContext<'_>,
    classes: &FileClasses,
    module: &mut Module,
    runtime: &mut Runtime,
) -> Result<(), Unsupported> {
    let ir = context.ir;
    for (bridge, function, ty) in &classes.bridges {
        let (function, ty) = (*function, *ty);
        let OverrideBridge { class, member, .. } = bridge.clone();
        let mut entered = None;
        let (declared, implemented, target_slot, direct) = match member {
            BridgedMember::Method {
                declared,
                target_slot,
                target,
            } => {
                let base = &ir.functions[declared as usize];
                let implementation = &ir.functions[target as usize];
                if base.params.len() != implementation.params.len() {
                    return Err(format!(
                        "an override bridge whose operands disagree with the member it overrides \
                         (`{}`)",
                        implementation.name
                    ));
                }
                (
                    (base.params.clone(), base.ret),
                    (implementation.params.clone(), implementation.ret),
                    target_slot,
                    Some(target),
                )
            }
            BridgedMember::DeclaredMethod {
                parameters,
                result,
                target_slot,
                target,
            } => {
                let implementation = &ir.functions[target as usize];
                if parameters.len() != implementation.params.len() {
                    return Err(format!(
                        "an override bridge whose operands disagree with the member it overrides \
                         (`{}`)",
                        implementation.name
                    ));
                }
                (
                    (parameters.to_vec(), result),
                    (implementation.params.clone(), implementation.ret),
                    target_slot,
                    Some(target),
                )
            }
            BridgedMember::CheckedDependencyMethod {
                parameters,
                checks: _,
                rejection: _,
                result,
                target_slot,
                target,
            } => {
                let implementation = &ir.functions[target as usize];
                if parameters.len() != implementation.params.len() {
                    return Err(format!(
                        "a checked bridge whose operands disagree with the member it overrides \
                         (`{}`)",
                        implementation.name
                    ));
                }
                (
                    (parameters.to_vec(), result),
                    (implementation.params.clone(), implementation.ret),
                    target_slot,
                    Some(target),
                )
            }
            BridgedMember::Entered {
                declared,
                implemented,
                function,
            } => {
                entered = Some(function);
                (
                    (declared.0.into_vec(), declared.1),
                    (implemented.0.into_vec(), implemented.1),
                    None,
                    None,
                )
            }
            BridgedMember::Function {
                arity,
                target_slot,
                target,
            } => {
                let implementation = &ir.functions[target as usize];
                let owner = ir.classes[class as usize].fq_name_id();
                if implementation.params.len() != arity
                    || implementation.dispatch_receiver != Some(owner)
                {
                    return Err(format!(
                        "a function bridge whose target does not match its class or arity (`{}`)",
                        implementation.name
                    ));
                }
                let erased = Ty::obj_name(krusty::types::wk::any());
                (
                    (vec![erased; arity], erased),
                    (implementation.params.clone(), implementation.ret),
                    Some(target_slot),
                    None,
                )
            }
            BridgedMember::Accessor {
                declared,
                implemented,
                operands,
                setter,
                target_slot,
            } => (
                operand_accessor_types(
                    operands.iter().map(|&(declared, _)| declared),
                    declared,
                    setter,
                ),
                operand_accessor_types(
                    operands.iter().map(|&(_, implemented)| implemented),
                    implemented,
                    setter,
                ),
                Some(target_slot),
                None,
            ),
        };
        let mut parameters = vec![Ty::obj_name(ir.classes[class as usize].fq_name)];
        parameters.extend(declared.0.iter().copied());
        let mut body = Body::new(
            context,
            module,
            runtime,
            &parameters,
            krusty::fx_hash::HashMap::default(),
            declared.1,
        );
        for (index, tested) in bridge.tested.iter().enumerate() {
            if let Some(tested) = *tested {
                body.check_function_argument(index as u32 + 1, tested)?;
            }
        }
        // A checked bridge rejects an argument of another type than the override takes, either by
        // casting or by answering a collection special bridge's neutral value.
        if let BridgedMember::CheckedDependencyMethod {
            checks, rejection, ..
        } = &bridge.member
        {
            let declared_result =
                super::super::super::interface_members::result_signature(declared.1)?;
            for (index, &check) in checks.iter().enumerate() {
                let slot = index as u32 + 1;
                match check {
                    BridgeArgumentCheck::None => {}
                    BridgeArgumentCheck::Cast(tested) => {
                        body.check_function_argument(slot, tested)?;
                    }
                    BridgeArgumentCheck::SpecialReject {
                        tested,
                        rejects_null,
                    } => {
                        let rejected = rejection
                            .ok_or("a special bridge check without its rejection answer")?;
                        if let Some(tested) = tested {
                            let target = if rejects_null {
                                tested.non_null()
                            } else {
                                Ty::nullable(tested)
                            };
                            if body.emit_argument_type_test(slot, target)? {
                                body.code.if_(BlockType::Empty).else_();
                                super::super::super::interface_members::emit_rejection(
                                    &mut body.code,
                                    rejected,
                                    &declared_result,
                                )
                                .ok_or("a special bridge rejection incompatible with its result")?;
                                body.code.end();
                            }
                        } else if rejects_null {
                            body.code
                                .local_get(slot)
                                .ref_is_null()
                                .if_(BlockType::Empty);
                            super::super::super::interface_members::emit_rejection(
                                &mut body.code,
                                rejected,
                                &declared_result,
                            )
                            .ok_or("a special bridge rejection incompatible with its result")?;
                            body.code.end();
                        }
                    }
                }
            }
        }
        body.code.local_get(0);
        for (index, (from, to)) in declared.0.iter().zip(&implemented.0).enumerate() {
            if *to == Ty::Unit {
                // The operand is the `Unit` instance the implementation's slot receives.
                body.unit_argument(*to);
                continue;
            }
            if *to == Ty::Nothing {
                // `Nothing` parameters are carried as `REFERENCE` (`parameter_carrier_of`),
                // matching the erased declared operand without dropping it.
                body.code.local_get(index as u32 + 1);
                body.coerce_emitted_value(
                    *from,
                    Ty::nullable(Ty::obj_name(krusty::types::wk::any())),
                )?;
                continue;
            }
            body.code.local_get(index as u32 + 1);
            body.coerce_emitted_value(*from, *to)?;
        }
        match target_slot {
            Some(slot) => {
                let table_type = classes.forms[class as usize]
                    .table_type
                    .ok_or("an override bridge in a class with no table type")?;
                let target_type = classes
                    .slot_type(class, slot)
                    .ok_or("an override bridge forwarding through an untyped slot")?;
                body.code.local_get(0);
                body.table_of_object();
                body.code
                    .ref_cast(false, HeapType::Concrete(table_type))
                    .struct_get(table_type, slot_field(slot))
                    .call_ref(target_type);
            }
            None => {
                let direct = entered
                    .or_else(|| {
                        direct.and_then(|target| {
                            context.functions.get(target as usize).copied().flatten()
                        })
                    })
                    .ok_or("an override bridge to a function with no emitted body")?;
                body.code.call(direct);
            }
        }
        if implemented.1 == Ty::Nothing {
            // An override returning `Nothing` never returns normally, so the bridge's
            // declared result follows an unreachable call.
            body.code.unreachable();
        } else {
            body.coerce_emitted_value(implemented.1, declared.1)?;
        }
        let (code, locals) = body.finish();
        module.define(function, Function { ty, locals, code });
    }
    Ok(())
}
