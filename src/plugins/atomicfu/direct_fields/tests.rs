use super::*;
use std::collections::HashMap;

/// Execute the ordinary field/exchange fragment this test gives the real rewriter. An object is
/// supplied in parameter zero; the interpreter's single field starts at one.
fn evaluate(ir: &IrFile, id: u32, slots: &mut HashMap<u32, i32>, field: &mut i32) -> i32 {
    match ir.expr(id) {
        IrExpr::Const(IrConst::Int(value)) => *value,
        IrExpr::GetValue(slot) => slots[slot],
        IrExpr::Variable {
            index,
            init: Some(value),
            ..
        } => {
            let value = evaluate(ir, *value, slots, field);
            slots.insert(*index, value);
            0
        }
        IrExpr::Block { stmts, value } => {
            for &statement in stmts {
                evaluate(ir, statement, slots, field);
            }
            value.map_or(0, |value| evaluate(ir, value, slots, field))
        }
        IrExpr::GetField { receiver, .. } => {
            assert_eq!(evaluate(ir, *receiver, slots, field), 0);
            *field
        }
        IrExpr::SetField {
            receiver, value, ..
        } => {
            assert_eq!(evaluate(ir, *receiver, slots, field), 0);
            *field = evaluate(ir, *value, slots, field);
            0
        }
        IrExpr::Checked(operation) => {
            let IrCheckedOperation::AtomicField {
                operation: AtomicOperation::Exchange,
                storage: crate::ir::IrAtomicFieldStorage::Instance { receiver, .. },
                operands,
            } = &**operation
            else {
                panic!("unexpected checked operation in the exchange fragment: {operation:?}");
            };
            assert_eq!(evaluate(ir, *receiver, slots, field), 0);
            let update = evaluate(ir, operands[0], slots, field);
            std::mem::replace(field, update)
        }
        other => panic!("unexpected instruction in the exchange fragment: {other:?}"),
    }
}

#[test]
fn capturing_an_atomic_receiver_does_not_overwrite_an_existing_argument_binding() {
    for representation in [
        FieldRepresentation::WasmValue,
        FieldRepresentation::NativeAtomic,
    ] {
        let mut ir = IrFile::default();
        let mut class = crate::ir::test_support::blank_class("Cell");
        class.fields.push(
            crate::ir::IrField::new("value".into(), Ty::Int)
                .with_is_atomic(representation == FieldRepresentation::NativeAtomic),
        );
        ir.classes.push(class);
        let initial = ir.add_expr(IrExpr::Const(IrConst::Int(17)));
        let declaration = ir.add_expr(IrExpr::Variable {
            index: 100_000,
            ty: Ty::Int,
            init: Some(initial),
            named: true,
        });
        let instance = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(instance, Ty::obj("Cell"));
        let argument = ir.add_expr(IrExpr::GetValue(100_000));
        let operation = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let returned = ir.add_expr(IrExpr::GetValue(100_000));
        let root = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration, operation],
            value: Some(returned),
        });
        ir.add_fun(crate::ir::IrFunction {
            name: "exchangeThenReadArgument".into(),
            params: vec![Ty::obj("Cell")],
            ret: Ty::Int,
            body: Some(root),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        rewrite(
            &mut ir,
            &[],
            &[DirectOperation {
                expression: operation,
                instance,
                index: None,
                arguments: vec![argument],
                class: 0,
                field: 0,
                value: AtomicValue::Int,
                op: AtomicOp::GetAndSet,
                delegated: false,
            }],
            representation,
        );
        let types = ir.declared_value_slot_types(root);
        assert_eq!(types[&100_000], Ty::Int);
        let mut slots = HashMap::default();
        slots.insert(0, 0);
        let mut field = 1;
        assert_eq!(evaluate(&ir, root, &mut slots, &mut field), 17);
        assert_eq!(field, 17);
        assert_eq!(slots[&100_000], 17);
    }
}

/// How each element access of the rewritten fragment reaches the array: an atomic load or store,
/// or a plain array read or write.
fn element_accesses(ir: &IrFile) -> Vec<&'static str> {
    ir.exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Checked(operation) => match &**operation {
                IrCheckedOperation::AtomicArrayElement {
                    operation: AtomicOperation::Load,
                    ..
                } => Some("atomic load"),
                IrCheckedOperation::AtomicArrayElement {
                    operation: AtomicOperation::Store,
                    ..
                } => Some("atomic store"),
                other => panic!("unexpected checked operation in an element access: {other:?}"),
            },
            IrExpr::Call { callee, .. } => match &**callee {
                crate::ir::Callee::Intrinsic {
                    operation: crate::ir::IrIntrinsic::ArraySet { .. },
                    ..
                } => Some("array write"),
                crate::ir::Callee::Intrinsic { operation, .. }
                    if *operation == crate::ir::IrIntrinsic::array_get() =>
                {
                    Some("array read")
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn native_atomic_array_elements_are_read_and_written_atomically() {
    for (representation, expected) in [
        (
            FieldRepresentation::WasmValue,
            vec!["array read", "array write"],
        ),
        (
            FieldRepresentation::NativeAtomic,
            vec!["atomic load", "atomic store"],
        ),
    ] {
        let mut ir = IrFile::default();
        let mut class = crate::ir::test_support::blank_class("Slots");
        class
            .fields
            .push(crate::ir::IrField::new("slots".into(), Ty::array(Ty::Int)));
        ir.classes.push(class);
        let mut operations = Vec::new();
        let mut statements = Vec::new();
        for (op, arguments) in [(AtomicOp::Get, 0), (AtomicOp::Set, 1)] {
            let instance = ir.add_expr(IrExpr::GetValue(0));
            ir.set_logical_type(instance, Ty::obj("Slots"));
            let index = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
            let arguments = (0..arguments)
                .map(|_| ir.add_expr(IrExpr::Const(IrConst::Int(7))))
                .collect();
            let expression = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
            statements.push(expression);
            operations.push(DirectOperation {
                expression,
                instance,
                index: Some(index),
                arguments,
                class: 0,
                field: 0,
                value: AtomicValue::Int,
                op,
                delegated: false,
            });
        }
        let root = ir.add_expr(IrExpr::Block {
            stmts: statements,
            value: None,
        });
        ir.add_fun(crate::ir::IrFunction {
            name: "readThenWriteElement".into(),
            params: vec![Ty::obj("Slots")],
            ret: Ty::Unit,
            body: Some(root),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        rewrite(&mut ir, &[], &operations, representation);
        assert_eq!(element_accesses(&ir), expected);
    }
}
