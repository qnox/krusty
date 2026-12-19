//! Box and carrier roles of value-class type operations.
//!
//! The value-class adaptation boundary records the exact unbox call -> type operation edge it
//! creates. Once the IR is final, this module consumes that provenance and records which classfile
//! name each primitive-array value-class type operation uses. Emission reads the record.

use super::representation::{carrier_slot, primitive_array_value_class};
use super::Under;
use krusty::fx_hash::HashSet;
use krusty::ir::{
    Callee, ExprId, IrExpr, IrFile, IrTypeOp, IrValueClassTypeOperation, IrValueClassTypeRole,
};
use krusty::types::Ty;

/// Record a generated value-class unbox call whose receiver is a type operation. Other receiver
/// shapes need no preservation during type erasure and therefore create no type-operation edge.
pub(super) fn record_unbox_type_operation_edge(ir: &mut IrFile, call: ExprId, receiver: ExprId) {
    if !matches!(ir.exprs.get(receiver as usize), Some(IrExpr::TypeOp { .. })) {
        return;
    }
    assert!(
        matches!(
            ir.exprs.get(call as usize),
            Some(IrExpr::Call {
                dispatch_receiver: Some(found),
                ..
            }) if *found == receiver
        ),
        "a value-class unbox edge must connect its call to its receiver"
    );
    assert!(
        ir.value_class_unbox_type_operation_edges
            .insert(call, receiver)
            .is_none_or(|recorded| recorded == receiver),
        "a value-class unbox call has one exact type-operation receiver"
    );
}

/// Record a generated null-safe value-class unbox call whose temporary holds a type operation.
/// Other values need no preservation during type erasure and therefore create no edge.
pub(super) fn record_null_safe_unbox_type_operation_edge(
    ir: &mut IrFile,
    call: ExprId,
    value: ExprId,
) {
    if !matches!(ir.exprs.get(value as usize), Some(IrExpr::TypeOp { .. })) {
        return;
    }
    assert!(
        matches!(ir.exprs.get(call as usize), Some(IrExpr::Call { .. })),
        "a null-safe value-class unbox edge must start at its call"
    );
    assert!(
        ir.value_class_null_safe_unbox_type_operation_edges
            .insert(call, value)
            .is_none_or(|recorded| recorded == value),
        "a null-safe value-class unbox call has one exact type-operation value"
    );
}

/// `call` is about to be replaced, so it is no longer the unbox operation this edge named.
pub(super) fn retire_unbox_type_operation_edge(ir: &mut IrFile, call: ExprId) {
    ir.value_class_unbox_type_operation_edges.remove(&call);
    ir.value_class_null_safe_unbox_type_operation_edges
        .remove(&call);
}

/// Exact type-operation receivers of generated value-class unbox calls still present in the IR.
pub(super) fn recorded_unbox_type_operation_receivers(
    ir: &IrFile,
) -> impl Iterator<Item = ExprId> + '_ {
    ir.value_class_unbox_type_operation_edges
        .iter()
        .map(|(&call, &receiver)| {
            assert!(
                matches!(
                    ir.exprs.get(call as usize),
                    Some(IrExpr::Call {
                        dispatch_receiver: Some(found),
                        ..
                    }) if *found == receiver
                ),
                "a recorded value-class unbox edge must still connect its call to its receiver"
            );
            assert!(
                matches!(ir.exprs.get(receiver as usize), Some(IrExpr::TypeOp { .. })),
                "a recorded value-class unbox receiver must still be a type operation"
            );
            receiver
        })
}

/// A primitive-array allocation or element read over a primitive-array value class has no JVM
/// method descriptor. Record its carrier so a later result classification can tell that fact from a
/// reference slot or a missing descriptor.
pub(super) fn record_primitive_array_allocation_carriers(ir: &mut IrFile, under: &Under) {
    let carriers = ir
        .exprs
        .iter()
        .enumerate()
        .filter_map(|(id, expr)| {
            let IrExpr::Call {
                callee: call_callee,
                dispatch_receiver,
                ..
            } = expr
            else {
                return None;
            };
            match &**call_callee {
                Callee::Intrinsic {
                    operation: krusty::ir::IrIntrinsic::PrimitiveArrayNew { element },
                    ..
                } => {
                    let carrier = carrier_slot(Ty::array(*element), under)?;
                    Some((id as ExprId, carrier))
                }
                Callee::Intrinsic {
                    operation: krusty::ir::IrIntrinsic::ArrayGet { .. },
                    ret,
                } => {
                    let receiver = (*dispatch_receiver)?;
                    let array_name = ir.checked_type(receiver)?.non_null().obj_internal()?;
                    let _ = primitive_array_value_class(array_name, under)?;
                    let vc = ret.non_null().obj_internal()?;
                    let carrier = under.get(&vc).copied()?;
                    Some((id as ExprId, carrier))
                }
                _ => None,
            }
        })
        .collect::<Vec<_>>();
    for (id, carrier) in carriers {
        ir.set_physical_type_if_absent(id, carrier);
    }
}

/// Record the classfile role of every type operation on a primitive-array value class.
pub(super) fn record_primitive_array_type_operations(ir: &mut IrFile, under: &Under) {
    let mut receivers = recorded_unbox_type_operation_receivers(ir).collect::<HashSet<_>>();
    ir.value_class_unbox_type_operation_edges.clear();
    // A null-safe unbox reads the same checked box through its temporary.
    for (call, value) in std::mem::take(&mut ir.value_class_null_safe_unbox_type_operation_edges) {
        assert!(
            matches!(ir.exprs.get(call as usize), Some(IrExpr::Call { .. }))
                && matches!(ir.exprs.get(value as usize), Some(IrExpr::TypeOp { .. })),
            "a recorded null-safe value-class unbox edge must still join its call and type operation"
        );
        receivers.insert(value);
    }
    for (id, expr) in ir.exprs.iter().enumerate() {
        let IrExpr::TypeOp {
            op,
            arg,
            type_operand,
            ..
        } = expr
        else {
            continue;
        };
        let Some(name) = type_operand.non_null().obj_internal() else {
            continue;
        };
        let Some((boxed_owner, carrier)) = primitive_array_value_class(name, under) else {
            continue;
        };
        let id = id as ExprId;
        let role = match op {
            IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf => IrValueClassTypeRole::Box,
            _ if receivers.contains(&id) => IrValueClassTypeRole::Box,
            // A checked cast from an erased reference still denotes the nominal box. The
            // consumer may unbox it separately; its carrier array is never that reference.
            _ if ir
                .physical_type(*arg)
                .or_else(|| ir.logical_type(*arg))
                .is_some_and(|source| source.is_erased_top()) =>
            {
                IrValueClassTypeRole::Box
            }
            _ => IrValueClassTypeRole::Carrier,
        };
        ir.value_class_type_operations.insert(
            id,
            IrValueClassTypeOperation {
                boxed_owner,
                carrier,
                role,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::IrTypeOp;
    use krusty::types::Ty;

    #[test]
    fn a_recorded_unbox_edge_distinguishes_an_ordinary_same_spelling_call() {
        let array = krusty::types::type_name("kotlin/UIntArray");
        let carrier = Ty::obj("kotlin/IntArray");
        let mut under = Under::default();
        under.insert(array, carrier);
        let mut ir = IrFile::default();
        let arg = ir.add_expr(IrExpr::GetValue(0));
        super::super::unboxing_rewrites::unbox_wrap(&mut ir, arg, array, &under);
        let unbox_cast = ir.value_class_unbox_type_operation_edges[&arg];
        let same_spelling_arg = ir.add_expr(IrExpr::GetValue(1));
        let same_spelling_cast = ir.add_expr(IrExpr::type_op(
            IrTypeOp::Cast,
            same_spelling_arg,
            Ty::obj_name(array),
        ));
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: krusty::types::type_name("sample/Ordinary"),
                name: "unbox-impl".to_string(),
                descriptor: "()[I".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: None,
            }),
            dispatch_receiver: Some(same_spelling_cast),
            args: vec![],
        });
        let instance = ir.add_expr(IrExpr::type_op(
            IrTypeOp::InstanceOf,
            same_spelling_arg,
            Ty::obj_name(array),
        ));

        record_primitive_array_type_operations(&mut ir, &under);

        let name = |id| {
            crate::value_classes::representation::type_operation_internal_name(
                ir.value_class_type_operations[&id],
            )
        };
        assert_eq!(
            ir.value_class_type_operations[&unbox_cast].role,
            IrValueClassTypeRole::Box
        );
        assert_eq!(name(unbox_cast), "kotlin/UIntArray");
        assert_eq!(
            ir.value_class_type_operations[&same_spelling_cast].role,
            IrValueClassTypeRole::Carrier
        );
        assert_eq!(name(same_spelling_cast), "[I");
        assert_eq!(
            ir.value_class_type_operations[&instance].role,
            IrValueClassTypeRole::Box
        );
        assert_eq!(name(instance), "kotlin/UIntArray");
        assert_eq!(
            krusty::jvm::names::type_descriptor(Ty::obj_name(array)),
            krusty::jvm::names::type_descriptor(carrier)
        );
    }

    #[test]
    fn an_erased_reference_cast_keeps_the_nominal_array_box() {
        let array = krusty::types::type_name("kotlin/UByteArray");
        let carrier = Ty::obj("kotlin/ByteArray");
        let under = [(array, carrier)].into_iter().collect();
        let mut ir = IrFile::default();
        let boxed = ir.add_expr(IrExpr::GetValue(0));
        ir.set_physical_type(boxed, Ty::obj("kotlin/Any"));
        let storage = ir.add_expr(IrExpr::GetValue(1));
        ir.set_physical_type(storage, carrier);
        let logical_box = ir.add_expr(IrExpr::GetValue(2));
        ir.set_logical_type(logical_box, Ty::obj("kotlin/Any"));
        let physical_storage = ir.add_expr(IrExpr::GetValue(3));
        ir.set_physical_type(physical_storage, carrier);
        ir.set_logical_type(physical_storage, Ty::obj("kotlin/Any"));
        let mut operations = Vec::new();
        for arg in [boxed, logical_box, storage, physical_storage] {
            for op in [
                IrTypeOp::Cast,
                IrTypeOp::CastNonNull,
                IrTypeOp::SafeCast,
                IrTypeOp::ImplicitCoercion,
            ] {
                operations.push(ir.add_expr(IrExpr::type_op(op, arg, Ty::obj_name(array))));
            }
        }
        record_primitive_array_type_operations(&mut ir, &under);
        assert_eq!(
            operations
                .into_iter()
                .map(|id| ir.value_class_type_operations[&id].role)
                .collect::<Vec<_>>(),
            [IrValueClassTypeRole::Box; 8]
                .into_iter()
                .chain([IrValueClassTypeRole::Carrier; 8])
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn replacing_a_recorded_unbox_call_drops_its_type_operation_edge() {
        let array = krusty::types::type_name("kotlin/UIntArray");
        let carrier = Ty::obj("kotlin/IntArray");
        let mut under = Under::default();
        under.insert(array, carrier);
        let mut ir = IrFile::default();
        let arg = ir.add_expr(IrExpr::GetValue(0));
        super::super::unboxing_rewrites::unbox_wrap(&mut ir, arg, array, &under);
        let unbox_cast = ir.value_class_unbox_type_operation_edges[&arg];
        ir.exprs[arg as usize] = IrExpr::Const(krusty::ir::IrConst::Int(0));
        retire_unbox_type_operation_edge(&mut ir, arg);

        record_primitive_array_type_operations(&mut ir, &under);

        assert_eq!(
            ir.value_class_type_operations[&unbox_cast].role,
            IrValueClassTypeRole::Carrier
        );
    }

    #[test]
    fn array_get_stamps_carrier_only_for_primitive_array_value_classes() {
        let uint = krusty::types::type_name("kotlin/UInt");
        let uint_array = krusty::types::type_name("kotlin/UIntArray");
        let mut under = Under::default();
        under.insert(uint, Ty::Int);
        under.insert(uint_array, Ty::obj("kotlin/IntArray"));

        let mut ir = IrFile::default();
        let prim_receiver = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(prim_receiver, Ty::obj_name(uint_array));
        let idx = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(0)));
        let prim_get = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: krusty::ir::IrIntrinsic::array_get(),
                ret: Ty::obj_name(uint),
            }),
            dispatch_receiver: Some(prim_receiver),
            args: vec![idx],
        });

        let ref_receiver = ir.add_expr(IrExpr::GetValue(1));
        ir.set_logical_type(
            ref_receiver,
            Ty::obj_args("kotlin/Array", &[Ty::obj_name(uint)]),
        );
        let ref_idx = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(0)));
        let ref_get = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: krusty::ir::IrIntrinsic::array_get(),
                ret: Ty::obj_name(uint),
            }),
            dispatch_receiver: Some(ref_receiver),
            args: vec![ref_idx],
        });

        record_primitive_array_allocation_carriers(&mut ir, &under);

        assert_eq!(ir.physical_type(prim_get), Some(Ty::Int));
        assert_eq!(ir.physical_type(ref_get), None);
    }
}
