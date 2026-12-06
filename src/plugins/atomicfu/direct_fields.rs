//! Wasm and Native realizations of a class's `Int`, `Long`, `Boolean` and reference atomics.
//!
//! Wasm atomicfu stores the value in an ordinary field and updates it with a plain
//! read-modify-write, which is what its runtime does (`AtomicInt.incrementAndGet` is `++value`).
//! Native stores the same value and updates it with a single atomic instruction, the checked
//! atomic field access the target realizes. The compilation target selects which of those
//! representations runs.
//!
//! Every operation captures its receiver and its arguments, in call order, before it reads or
//! writes the field. `compareAndSet(0, nextValue())` therefore calls `nextValue` when the
//! comparison fails, and `addAndGet` / `getAndSet` observe a field an argument has already
//! mutated. On Native, `addAndGet` then evaluates a copy of its delta again to form its result, as
//! kotlinc-native does ([`IrFile::reproduces_native_atomic_add_and_get_delta_copy`]).

use super::source_facts::{
    AtomicOp, AtomicValue, DirectAtomic, DirectOperation, FieldRepresentation,
};
use crate::ir::{IrBinOp, IrCheckedOperation, IrConst, IrExpr, IrFile, IrTypeOp};
use crate::libraries::AtomicOperation;
use crate::types::Ty;

pub(super) fn rewrite(
    ir: &mut IrFile,
    slots: &[DirectAtomic],
    operations: &[DirectOperation],
    representation: FieldRepresentation,
) {
    for slot in slots {
        retarget_field(ir, slot, representation);
    }
    // Reserve above every existing parameter, declaration and use in this IR file.
    let mut temp = ir.next_value_slot();
    for operation in operations {
        let mut statements = Vec::new();
        let value = Lowering {
            ir,
            temp: &mut temp,
            statements: &mut statements,
            operation,
            representation,
        }
        .emit();
        ir.exprs[operation.expression as usize] = IrExpr::Block {
            stmts: statements,
            value,
        };
        // The replacement answers what the read it replaces answered: at an inlined function's
        // erased type parameter, the reference the field holds.
        if let Some(erased) = ir.erased_inline_declaration_type(operation.expression) {
            ir.set_logical_type(operation.expression, erased);
        }
    }
}

fn retarget_field(ir: &mut IrFile, slot: &DirectAtomic, representation: FieldRepresentation) {
    let storage = &mut ir.classes[slot.class as usize].fields[slot.field as usize];
    storage.ty = slot.value.storage();
    storage.flags = storage.flags.with_is_final(false);
    if representation == FieldRepresentation::NativeAtomic {
        storage.flags = storage.flags.with_is_atomic(true);
    }
    let (store, initial) = slot.initializer;
    let initial = slot.value.stored(ir, initial);
    if let IrExpr::SetField { value, .. } = &mut ir.exprs[store as usize] {
        *value = initial;
    }
}

/// One operation, after its receiver and arguments have been named.
struct Lowering<'a> {
    ir: &'a mut IrFile,
    temp: &'a mut u32,
    statements: &'a mut Vec<u32>,
    operation: &'a DirectOperation,
    representation: FieldRepresentation,
}

impl Lowering<'_> {
    /// Receiver, then each argument, then the field operation.
    fn emit(mut self) -> Option<u32> {
        let class_ty = Ty::obj_name(self.ir.classes[self.operation.class as usize].fq_name);
        let storage = self.operation.value.storage();
        let receiver = self.operation.instance;
        let instance = self.capture(receiver, class_ty);
        let source_arguments = self.operation.arguments.clone();
        let arguments = source_arguments
            .iter()
            .copied()
            .map(|argument| {
                let stored = self.stored(argument);
                self.capture(stored, storage)
            })
            .collect::<Vec<_>>();
        match self.operation.op {
            AtomicOp::Get => {
                let read = self.read(instance);
                Some(self.loaded(read))
            }
            AtomicOp::Set => {
                let stored = self.write(instance, arguments[0]);
                self.statements.push(stored);
                None
            }
            AtomicOp::CompareAndSet => {
                Some(self.compare_and_set(instance, arguments[0], arguments[1]))
            }
            AtomicOp::GetAndSet => {
                let previous = self.exchange(instance, arguments[0]);
                Some(self.loaded(previous))
            }
            AtomicOp::GetAndAdd => Some(self.update(instance, arguments[0], IrBinOp::Add, None)),
            AtomicOp::AddAndGet => {
                let result_delta = self.add_and_get_result_delta(source_arguments[0], arguments[0]);
                Some(self.update(instance, arguments[0], IrBinOp::Add, Some(result_delta)))
            }
            AtomicOp::GetAndIncrement => Some(self.step(instance, false, true)),
            AtomicOp::IncrementAndGet => Some(self.step(instance, true, true)),
            AtomicOp::GetAndDecrement => Some(self.step(instance, false, false)),
            AtomicOp::DecrementAndGet => Some(self.step(instance, true, false)),
        }
    }

    fn compare_and_set(&mut self, instance: u32, expected: u32, update: u32) -> u32 {
        match self.representation {
            FieldRepresentation::WasmValue => {
                let current = self.read(instance);
                // The runtime compares a reference by identity, `value === expect`.
                let op = match self.operation.value {
                    AtomicValue::Reference(_) => IrBinOp::RefEq,
                    AtomicValue::Int | AtomicValue::Long | AtomicValue::Boolean => IrBinOp::Eq,
                };
                let equal = self
                    .ir
                    .add_expr(IrExpr::primitive_bin_op(op, current, expected));
                let store = self.write(instance, update);
                let yes = self.bool(true);
                let then_branch = self.ir.add_expr(IrExpr::Block {
                    stmts: vec![store],
                    value: Some(yes),
                });
                let no = self.bool(false);
                let decision = self.ir.add_expr(IrExpr::When {
                    branches: vec![(Some(equal), then_branch), (None, no)],
                    origin: crate::ir::IrWhenOrigin::Synthesized,
                });
                self.ir.set_logical_type(decision, Ty::Boolean);
                decision
            }
            FieldRepresentation::NativeAtomic => self.atomic(
                AtomicOperation::CompareAndSet,
                instance,
                vec![expected, update],
                Ty::Boolean,
            ),
        }
    }

    fn exchange(&mut self, instance: u32, update: u32) -> u32 {
        match self.representation {
            FieldRepresentation::WasmValue => {
                let loaded = self.read(instance);
                let previous = self.capture(loaded, self.operation.value.storage());
                let stored = self.write(instance, update);
                self.statements.push(stored);
                previous
            }
            FieldRepresentation::NativeAtomic => {
                let storage = self.operation.value.storage();
                self.atomic(AtomicOperation::Exchange, instance, vec![update], storage)
            }
        }
    }

    /// What `addAndGet` adds to the previous value for its result: the delta it captured, or on
    /// Native a copy of the delta's expression, evaluated after the update as kotlinc-native's
    /// `getAndAdd(delta) + delta` evaluates it.
    fn add_and_get_result_delta(&mut self, source: u32, captured: u32) -> u32 {
        let copies_delta = self.representation == FieldRepresentation::NativeAtomic
            && self.ir.reproduces_native_atomic_add_and_get_delta_copy();
        if copies_delta {
            crate::ir::clone::clone_expression_with_own_lambdas(self.ir, source)
        } else {
            captured
        }
    }

    /// An increment adds one. A decrement subtracts one from a plain field and adds minus one
    /// atomically, as the atomic instruction only adds.
    fn step(&mut self, instance: u32, returns_new: bool, increment: bool) -> u32 {
        let (delta, op) = match (increment, self.representation) {
            (true, _) => (self.unit(1), IrBinOp::Add),
            (false, FieldRepresentation::WasmValue) => (self.unit(1), IrBinOp::Sub),
            (false, FieldRepresentation::NativeAtomic) => (self.unit(-1), IrBinOp::Add),
        };
        self.update(instance, delta, op, returns_new.then_some(delta))
    }

    /// Apply `delta` to the field. The result is the previous value, or, given `result_delta`, the
    /// previous value combined with it.
    fn update(&mut self, instance: u32, delta: u32, op: IrBinOp, result_delta: Option<u32>) -> u32 {
        let value_ty = self.operation.value.ty();
        match self.representation {
            FieldRepresentation::WasmValue => {
                let loaded = self.read(instance);
                let previous = self.capture(loaded, value_ty);
                let updated = self.ir.add_arithmetic(op, previous, delta, value_ty);
                let stored = self.write(instance, updated);
                self.statements.push(stored);
                if result_delta.is_some() {
                    updated
                } else {
                    previous
                }
            }
            FieldRepresentation::NativeAtomic => {
                let previous = self.atomic(
                    AtomicOperation::FetchAndAdd,
                    instance,
                    vec![delta],
                    value_ty,
                );
                match result_delta {
                    Some(result_delta) => {
                        self.ir.add_arithmetic(op, previous, result_delta, value_ty)
                    }
                    None => previous,
                }
            }
        }
    }

    /// `value` as the field stores it: a reference atomic's value widened to the `Any?` it is
    /// stored as, which boxes a primitive type argument.
    fn stored(&mut self, value: u32) -> u32 {
        self.operation.value.stored(self.ir, value)
    }

    /// A value the field held, as the atomic's own type: a reference narrowed to its type
    /// argument, unboxing a primitive one. A read an inlined function makes at its own erased type
    /// parameter keeps that erasure, as kotlinc's inliner leaves it: the reference the field holds,
    /// which a `compareAndSet` of that value then finds by identity.
    fn loaded(&mut self, value: u32) -> u32 {
        let value = self.operation.value.boolean_read(self.ir, value);
        let ty = self
            .ir
            .erased_inline_declaration_type(self.operation.expression)
            .unwrap_or(self.operation.value.ty());
        self.coerced(value, ty)
    }

    fn coerced(&mut self, value: u32, ty: Ty) -> u32 {
        if !self.operation.value.is_reference() {
            return value;
        }
        self.ir
            .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, ty))
    }

    fn capture(&mut self, value: u32, ty: Ty) -> u32 {
        let index = *self.temp;
        *self.temp += 1;
        let declaration = self.ir.add_expr(IrExpr::Variable {
            index,
            ty,
            init: Some(value),
            named: false,
        });
        self.statements.push(declaration);
        self.ir.add_expr(IrExpr::GetValue(index))
    }

    fn read(&mut self, instance: u32) -> u32 {
        let class = self.operation.class;
        let index = self.operation.field;
        self.ir.add_expr(IrExpr::GetField {
            receiver: instance,
            class,
            index,
        })
    }

    fn write(&mut self, instance: u32, value: u32) -> u32 {
        let class = self.operation.class;
        let index = self.operation.field;
        self.ir.add_expr(IrExpr::SetField {
            receiver: instance,
            class,
            index,
            value,
        })
    }

    fn atomic(
        &mut self,
        operation: AtomicOperation,
        instance: u32,
        operands: Vec<u32>,
        result: Ty,
    ) -> u32 {
        let access = self
            .ir
            .add_expr(IrExpr::Checked(Box::new(IrCheckedOperation::AtomicField {
                operation,
                storage: crate::ir::IrAtomicFieldStorage::Instance {
                    receiver: instance,
                    class: self.operation.class,
                    index: self.operation.field,
                },
                operands,
            })));
        self.ir.set_logical_type(access, result);
        access
    }

    fn unit(&mut self, sign: i8) -> u32 {
        let value = self.operation.value;
        self.ir.add_expr(match value {
            AtomicValue::Int => IrExpr::Const(IrConst::Int(i32::from(sign))),
            AtomicValue::Long => IrExpr::Const(IrConst::Long(i64::from(sign))),
            AtomicValue::Boolean | AtomicValue::Reference(_) => {
                unreachable!("only a number atomic has arithmetic")
            }
        })
    }

    fn bool(&mut self, value: bool) -> u32 {
        self.ir.add_expr(IrExpr::Const(IrConst::Boolean(value)))
    }
}

#[cfg(test)]
mod tests;
