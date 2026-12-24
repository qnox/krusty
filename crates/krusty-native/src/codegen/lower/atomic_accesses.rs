//! Atomic accesses to a field or an array element: one Cranelift atomic instruction
//! per operation.
//!
//! The receiver and every operand are evaluated first, in order, before the instruction touches
//! the word. `CompareAndSet` answers whether the stored word was the expected one. `Exchange`,
//! `CompareAndExchange` and `FetchAndAdd` answer the word the instruction found; an operation that
//! returns the updated value adds the delta itself. A reference field is compared by identity.

use cranelift_codegen::ir::AtomicRmwOp;
use cranelift_codegen::ir::InstBuilder;
use krusty::ir::IrAtomicFieldStorage;
use krusty::libraries::AtomicOperation;

use super::*;

impl BodyLowering<'_, '_, '_> {
    pub(super) fn atomic_storage_type(&self, storage: IrAtomicFieldStorage) -> Result<Ty, String> {
        match storage {
            IrAtomicFieldStorage::Instance { class, index, .. } => {
                model::field_storage_ty(self.file.values, self.file.ir, class, index)
            }
            IrAtomicFieldStorage::Static(slot) => Ok(self.file.ir.statics[slot as usize].ty),
        }
    }

    pub(super) fn atomic_field(
        &mut self,
        operation: AtomicOperation,
        storage: IrAtomicFieldStorage,
        operands: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        if operands.len() != operation.operands() {
            return Err("an atomic field access without its operation's operands".into());
        }
        let ty = self.atomic_storage_type(storage)?;
        let carrier = self.carrier(ty);
        let clif = match carrier {
            Carrier::Scalar(clif, _) if clif.is_int() => clif,
            Carrier::Ref if operation != AtomicOperation::FetchAndAdd => types::I64,
            Carrier::Ref => return Err("an atomic addition to a reference field".into()),
            Carrier::Scalar(..) | Carrier::Void => {
                return Err(
                    "an atomic access to a field that is not integral or a reference".into(),
                );
            }
        };
        enum Address {
            Instance(Value),
            Static(u32),
        }
        let address = match storage {
            IrAtomicFieldStorage::Instance {
                receiver,
                class,
                index,
            } => {
                let Some(object) = self.receiver(receiver)? else {
                    return Ok(None);
                };
                let offset = self.file.model.layout(class).fields[index as usize].offset;
                Address::Instance(self.builder.ins().iadd_imm_s(object, i64::from(offset)))
            }
            IrAtomicFieldStorage::Static(slot) => Address::Static(slot),
        };
        let mut values = Vec::with_capacity(operands.len());
        for &operand in operands {
            let Some(value) = self.coerce(operand, ty)? else {
                return Ok(None);
            };
            values.push(value);
        }
        if self.terminated {
            return Ok(None);
        }
        let address = match address {
            Address::Instance(address) => address,
            Address::Static(slot) => {
                self.initialize_static_owner(slot)?;
                self.data_address(self.file.statics[slot as usize])
            }
        };
        Ok(self.atomic_access(operation, clif, address, &values))
    }

    /// The atomic access `operation` to the word of width `clif` at `address`, with `values` its
    /// operation's operands: what it answers, or nothing for a store.
    pub(super) fn atomic_access(
        &mut self,
        operation: AtomicOperation,
        clif: types::Type,
        address: Value,
        values: &[Value],
    ) -> Option<Value> {
        let flags = super::trusted();
        Some(match operation {
            AtomicOperation::Load => self.builder.ins().atomic_load(clif, flags, address),
            AtomicOperation::Store => {
                self.builder.ins().atomic_store(flags, values[0], address);
                return None;
            }
            AtomicOperation::Exchange => {
                self.builder
                    .ins()
                    .atomic_rmw(clif, flags, AtomicRmwOp::Xchg, address, values[0])
            }
            AtomicOperation::FetchAndAdd => {
                self.builder
                    .ins()
                    .atomic_rmw(clif, flags, AtomicRmwOp::Add, address, values[0])
            }
            AtomicOperation::CompareAndSet => {
                let found = self
                    .builder
                    .ins()
                    .atomic_cas(flags, address, values[0], values[1]);
                self.builder.ins().icmp(IntCC::Equal, found, values[0])
            }
            AtomicOperation::CompareAndExchange => self
                .builder
                .ins()
                .atomic_cas(flags, address, values[0], values[1]),
        })
    }
}

impl BodyLowering<'_, '_, '_> {
    /// The atomic access `operation` to the element `index` of `array`, after proving the index
    /// is inside the array. A reference array's element is compared by identity.
    pub(super) fn atomic_array_element(
        &mut self,
        operation: AtomicOperation,
        array: u32,
        index: u32,
        operands: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        if operands.len() != operation.operands() {
            return Err("an atomic array element access without its operation's operands".into());
        }
        let (object, shape) = self.array_of(array)?;
        let clif = match self.carrier(shape.stored) {
            Carrier::Scalar(clif, _) if clif.is_int() => clif,
            Carrier::Ref if operation != AtomicOperation::FetchAndAdd => types::I64,
            Carrier::Ref => return Err("an atomic addition to a reference array element".into()),
            Carrier::Scalar(..) | Carrier::Void => {
                return Err(
                    "an atomic access to an array element that is not integral or a reference"
                        .into(),
                )
            }
        };
        let index = self.coerce(index, Ty::Int)?;
        let mut values = Vec::with_capacity(operands.len());
        for &operand in operands {
            let Some(value) = self.coerce(operand, shape.stored)? else {
                return Ok(None);
            };
            values.push(value);
        }
        if self.terminated {
            return Ok(None);
        }
        let Some(index) = index else {
            return Err("an array index of no value".into());
        };
        let address = self.element_address(object, index, shape.stride)?;
        Ok(self.atomic_access(operation, clif, address, &values))
    }
}
