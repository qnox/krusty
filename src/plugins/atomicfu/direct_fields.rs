//! Wasm and Native realizations of a class's `Int`, `Long`, `Boolean` and reference atomics, and
//! of its atomic arrays.
//!
//! Wasm atomicfu stores the value in an ordinary field and updates it with a plain
//! read-modify-write, which is what its runtime does (`AtomicInt.incrementAndGet` is `++value`).
//! Native stores the same value and updates it with a single atomic instruction, the checked
//! atomic field access the target realizes. The compilation target selects which of those
//! representations runs.
//!
//! An atomic array's field holds an array of its elements' values (`IntArray`, `LongArray`, or
//! `Array<Any?>`, a Boolean element stored as the `Int` 1 or 0), whose elements are updated as a
//! field is: with plain reads and writes on Wasm, as its runtime's array of atomics does, and with
//! the atomic element accesses on Native, which `kotlin.concurrent`'s atomic arrays, the arrays
//! kotlinc's Native transform makes, apply to the same array.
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

/// Lower the atomics properties are delegated to. The field keeps the property's value under the
/// name kotlinc's transform gives it, `x$volatile`, no longer the delegate the property's accessors
/// forward to. On the JVM every access to it is volatile.
pub(super) fn rewrite_delegates(
    ir: &mut IrFile,
    slots: &[DirectAtomic],
    operations: &[DirectOperation],
    representation: FieldRepresentation,
    volatile: bool,
) {
    // The receiver and the property reference a delegate's accessor passes identify the property
    // the atomic is the storage of, so nothing reads them once the accessor reads the field.
    let identifying = operations
        .iter()
        .filter_map(|operation| match &ir.exprs[operation.expression as usize] {
            IrExpr::Call { args, .. } => Some(args.iter().take(2).copied().collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect::<Vec<_>>();
    rewrite(ir, slots, operations, representation);
    for expression in identifying {
        ir.exprs[expression as usize] = IrExpr::Const(IrConst::Null);
    }
    for slot in slots {
        // The property no longer has a delegate field; its metadata records no storage, as
        // kotlinc's, whose transform removes the delegate before they are written.
        for property in &mut ir.classes[slot.class as usize].properties {
            if property.delegate_field == Some(slot.field) {
                property.delegate_field = None;
            }
        }
        let storage = &mut ir.classes[slot.class as usize].fields[slot.field as usize];
        let property = storage
            .name
            .strip_suffix("$delegate")
            .unwrap_or(&storage.name);
        storage.name = format!("{property}$volatile");
        storage.flags = storage
            .flags
            .with_property_delegate(false)
            .with_compiler_generated(true)
            .with_is_atomic(volatile || representation == FieldRepresentation::NativeAtomic);
    }
}

fn retarget_field(ir: &mut IrFile, slot: &DirectAtomic, representation: FieldRepresentation) {
    let (store, initial) = slot.initializer;
    let initial = if slot.array {
        let array_type = Ty::array(slot.value.storage());
        ir.classes[slot.class as usize].fields[slot.field as usize].ty = array_type;
        let array = ir.add_expr(IrExpr::NewArray {
            array_type,
            size: initial,
        });
        ir.set_logical_type(array, array_type);
        array
    } else {
        let storage = &mut ir.classes[slot.class as usize].fields[slot.field as usize];
        storage.ty = slot.value.storage();
        storage.flags = storage.flags.with_is_final(false);
        if representation == FieldRepresentation::NativeAtomic {
            storage.flags = storage.flags.with_is_atomic(true);
        }
        slot.value.stored(ir, initial)
    };
    if let IrExpr::SetField { value, .. } = &mut ir.exprs[store as usize] {
        *value = initial;
    }
}

/// Where an operation's value is stored: the atomic's field of an instance, or an element of the
/// array an atomic array's field holds.
#[derive(Clone, Copy)]
enum Location {
    Field { instance: u32 },
    Element { array: u32, index: u32 },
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
    /// Receiver, then the element's index, then each argument, then the field operation.
    fn emit(mut self) -> Option<u32> {
        let class_ty = Ty::obj_name(self.ir.classes[self.operation.class as usize].fq_name);
        let storage = self.operation.value.storage();
        let receiver = self.operation.instance;
        let instance = if self.operation.delegated {
            receiver
        } else {
            self.capture(receiver, class_ty)
        };
        if self.operation.op == AtomicOp::Size {
            let array = self.array(instance);
            return Some(self.ir.add_expr(IrExpr::Call {
                callee: Box::new(crate::ir::Callee::Intrinsic {
                    operation: crate::ir::IrIntrinsic::ArraySize,
                    ret: Ty::Int,
                }),
                dispatch_receiver: Some(array),
                args: Vec::new(),
            }));
        }
        let instance = match self.operation.index {
            Some(index) => {
                let array = self.array(instance);
                let array = self.capture(array, Ty::array(storage));
                let index = self.capture(index, Ty::Int);
                Location::Element { array, index }
            }
            None => Location::Field { instance },
        };
        let source_arguments = self.operation.arguments.clone();
        let arguments = source_arguments
            .iter()
            .copied()
            .map(|argument| {
                let stored = self.stored(argument);
                if self.operation.delegated {
                    stored
                } else {
                    self.capture(stored, storage)
                }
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
            AtomicOp::Size => unreachable!("an atomic array's size is read before its elements"),
        }
    }

    /// The array an atomic array's field of `instance` holds.
    fn array(&mut self, instance: u32) -> u32 {
        let array = self.ir.add_expr(IrExpr::GetField {
            receiver: instance,
            class: self.operation.class,
            index: self.operation.field,
        });
        self.ir
            .set_logical_type(array, Ty::array(self.operation.value.storage()));
        array
    }

    fn compare_and_set(&mut self, instance: Location, expected: u32, update: u32) -> u32 {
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

    fn exchange(&mut self, instance: Location, update: u32) -> u32 {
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
    fn step(&mut self, instance: Location, returns_new: bool, increment: bool) -> u32 {
        let (delta, op) = match (increment, self.representation) {
            (true, _) => (self.unit(1), IrBinOp::Add),
            (false, FieldRepresentation::WasmValue) => (self.unit(1), IrBinOp::Sub),
            (false, FieldRepresentation::NativeAtomic) => (self.unit(-1), IrBinOp::Add),
        };
        self.update(instance, delta, op, returns_new.then_some(delta))
    }

    /// Apply `delta` to the field. The result is the previous value, or, given `result_delta`, the
    /// previous value combined with it.
    fn update(
        &mut self,
        instance: Location,
        delta: u32,
        op: IrBinOp,
        result_delta: Option<u32>,
    ) -> u32 {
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

    fn read(&mut self, location: Location) -> u32 {
        match location {
            Location::Field { instance } => self.ir.add_expr(IrExpr::GetField {
                receiver: instance,
                class: self.operation.class,
                index: self.operation.field,
            }),
            Location::Element { .. }
                if self.representation == FieldRepresentation::NativeAtomic =>
            {
                let storage = self.operation.value.storage();
                self.atomic(AtomicOperation::Load, location, Vec::new(), storage)
            }
            Location::Element { array, index } => {
                let storage = self.operation.value.storage();
                let read = self.element(
                    crate::ir::IrIntrinsic::array_get(),
                    storage,
                    array,
                    vec![index],
                );
                self.ir.set_logical_type(read, storage);
                read
            }
        }
    }

    fn write(&mut self, location: Location, value: u32) -> u32 {
        match location {
            Location::Field { instance } => self.ir.add_expr(IrExpr::SetField {
                receiver: instance,
                class: self.operation.class,
                index: self.operation.field,
                value,
            }),
            Location::Element { .. }
                if self.representation == FieldRepresentation::NativeAtomic =>
            {
                self.atomic(AtomicOperation::Store, location, vec![value], Ty::Unit)
            }
            Location::Element { array, index } => self.element(
                crate::ir::IrIntrinsic::array_set(),
                Ty::Unit,
                array,
                vec![index, value],
            ),
        }
    }

    /// A read or write of an atomic array's element.
    fn element(
        &mut self,
        operation: crate::ir::IrIntrinsic,
        ret: Ty,
        array: u32,
        args: Vec<u32>,
    ) -> u32 {
        self.ir.add_expr(IrExpr::Call {
            callee: Box::new(crate::ir::Callee::Intrinsic { operation, ret }),
            dispatch_receiver: Some(array),
            args,
        })
    }

    fn atomic(
        &mut self,
        operation: AtomicOperation,
        location: Location,
        operands: Vec<u32>,
        result: Ty,
    ) -> u32 {
        let checked = match location {
            Location::Field { instance } => IrCheckedOperation::AtomicField {
                operation,
                storage: crate::ir::IrAtomicFieldStorage::Instance {
                    receiver: instance,
                    class: self.operation.class,
                    index: self.operation.field,
                },
                operands,
            },
            Location::Element { array, index } => IrCheckedOperation::AtomicArrayElement {
                operation,
                array,
                index,
                operands,
            },
        };
        let access = self.ir.add_expr(IrExpr::Checked(Box::new(checked)));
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
