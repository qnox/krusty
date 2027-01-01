//! Arrays: one object shape, a stride from the element type, and a bounds check at every access.
//!
//! Owning arrays have a header, a length, then the elements. Unsigned array value classes retain
//! an owning signed array through a nominal view. What distinguishes
//! an `IntArray` from an `Array<String>` is two numbers in its type descriptor: how wide an element
//! is, and whether the collector should look inside. That is why the array types are the RUNTIME's
//! rather than something each file emits: an array's descriptor depends on the element width, not
//! on the element type a program wrote, so `Array<String>` and `Array<Foo>` are the same type here
//! and there is nothing per-program to declare.
//!
//! **Every access is bounds-checked.** Kotlin throws `IndexOutOfBoundsException`; there are no
//! exceptions yet, so an out-of-range index is a diagnosable exit, as a failed cast already is. The
//! check is a comparison against the array's own length, and comparing it unsigned is what makes a
//! negative index safe too: as an unsigned number, -1 is larger than any length.

use super::*;

/// `sizeof(KArray)`: the object header, the length, and the padding that keeps an 8-byte element
/// aligned. Elements begin here, which is exactly what the descriptor tells the collector.
pub(super) const ELEMENTS: i64 = 16;
/// Where the length sits inside that header.
const LENGTH: i32 = 8;

/// The byte offset of element `index` past the array's header, as a 64-bit address component.
///
/// The index is inside the array, so it is non-negative and widening it unsigned is exact. The
/// scaling happens after the widening: scaled in 32 bits, the offset of an element past the first
/// `2^31 / stride` of a large array would wrap and address memory before it.
///
/// An element width is a power of two, and that scaling is a shift: an instruction selector folds
/// a shifted index into the access's addressing mode, where a multiplication stays an instruction
/// of its own before every load and store.
fn element_offset(builder: &mut FunctionBuilder<'_>, index: Value, stride: u32) -> Value {
    let index = builder.ins().uextend(types::I64, index);
    if stride.is_power_of_two() {
        return match stride.trailing_zeros() {
            0 => index,
            shift => builder.ins().ishl_imm_u(index, i64::from(shift)),
        };
    }
    let stride = builder.ins().iconst(types::I64, i64::from(stride));
    builder.ins().imul(index, stride)
}

/// The runtime type and element stride for an array type, or the decline naming it.
pub(super) fn array_type(array: Ty) -> Result<(&'static str, u32), Unsupported> {
    if array.non_null().is_reference_array() {
        return Ok(("kt_type_array", 8));
    }
    let Some(element) = array.non_null().array_elem() else {
        return Err(declined!("an array of `{array:?}`"));
    };
    Ok(match element {
        Ty::Byte => ("kt_type_byte_array", 1),
        Ty::Short => ("kt_type_short_array", 2),
        Ty::Int => ("kt_type_int_array", 4),
        Ty::Long => ("kt_type_long_array", 8),
        Ty::Char => ("kt_type_char_array", 2),
        Ty::Boolean => ("kt_type_boolean_array", 1),
        Ty::Float => ("kt_type_float_array", 4),
        Ty::Double => ("kt_type_double_array", 8),
        // An unsigned array is a value class over the signed array of the same width, so it takes
        // that array's STRIDE — the elements are those bits and only the reading of them is
        // unsigned — and its OWN descriptor, because `UIntArray` and `IntArray` are distinct
        // classes and `is IntArray` has to be able to tell them apart.
        Ty::UByte => ("kt_type_ubyte_array", 1),
        Ty::UShort => ("kt_type_ushort_array", 2),
        Ty::UInt => ("kt_type_uint_array", 4),
        Ty::ULong => ("kt_type_ulong_array", 8),
        other => return Err(declined!("an array of `{other:?}`")),
    })
}

/// The type a slot of `array` holds: `Any?` for a reference array, the element type otherwise.
pub(super) fn stored_element(array: Ty) -> Option<Ty> {
    let element = array.non_null().array_read_elem()?;
    Some(if array.non_null().is_reference_array() {
        any()
    } else {
        element
    })
}

/// What an array holds, which is not always what its element type says. An `Array<Int>` STORES
/// references — boxed `Int`s — while an `IntArray` stores the `Int`s themselves, and the two have
/// different strides and different carriers at every load and store. Conflating them reads four
/// bytes out of an eight-byte slot.
pub(super) struct Shape {
    pub(super) descriptor: DataId,
    pub(super) stride: u32,
    /// The type a slot actually holds: `Any?` for a reference array, the element type otherwise.
    pub(super) stored: Ty,
}

/// Whether an element access proves its index against the array's length.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum IndexCheck {
    Checked,
    Unchecked,
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    pub(super) fn array_shape(&mut self, array: Ty) -> Result<Shape, Unsupported> {
        let (symbol, stride) = array_type(array)?;
        let stored = stored_element(array).ok_or_else(|| format!("an array of `{array:?}`"))?;
        let descriptor = self.file.import_data(symbol)?;
        Ok(Shape {
            descriptor,
            stride,
            stored,
        })
    }

    /// The array an access names, checked non-null.
    pub(super) fn array_of(&mut self, receiver: u32) -> Result<(Value, Shape), Unsupported> {
        let ty = self
            .checked_type(receiver)
            .ok_or_else(|| "an array access on an undetermined type".to_string())?;
        let shape = self.array_shape(ty)?;
        let array = self.reference(receiver)?;
        self.null_check(array)?;
        Ok((self.array_storage(array, &shape)?, shape))
    }

    /// The owning array used for inline element addressing. An unsigned array is a nominal
    /// value-class view; its declared element is unsigned, while its retained owner is signed.
    fn array_storage(&mut self, array: Value, shape: &Shape) -> Result<Value, Unsupported> {
        if !shape.stored.is_unsigned() {
            return Ok(array);
        }
        self.runtime_call("kt_array_storage", &[any()], any(), &[array])?
            .ok_or_else(|| "an unsigned array view without its signed storage".into())
    }

    /// The address of one element, after proving the index is inside the array.
    pub(super) fn element_address(
        &mut self,
        array: Value,
        index: Value,
        stride: u32,
    ) -> Result<Value, Unsupported> {
        self.checked_element_address(array, index, stride, IndexCheck::Checked)
    }

    /// The address of one element; with [`IndexCheck::Unchecked`] the caller has guaranteed the
    /// index is inside the array and no bounds test is emitted.
    fn checked_element_address(
        &mut self,
        array: Value,
        index: Value,
        stride: u32,
        check: IndexCheck,
    ) -> Result<Value, Unsupported> {
        if check == IndexCheck::Checked {
            self.bounds_check(array, index)?;
        }
        let offset = element_offset(self.builder, index, stride);
        let start = self.builder.ins().iconst(types::I64, ELEMENTS);
        let base = self.builder.ins().iadd(array, start);
        Ok(self.builder.ins().iadd(base, offset))
    }

    fn bounds_check(&mut self, array: Value, index: Value) -> Result<(), Unsupported> {
        let length = self
            .builder
            .ins()
            .load(types::I32, trusted(), array, LENGTH);
        // Unsigned: a negative index is a very large one, so one comparison covers both ends.
        let outside = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, index, length);
        let (branch, passed) =
            self.fail_if(outside, CheckFailure::IndexOutOfBounds, &[index, length])?;
        let fact = dominated_checks::Fact::InBounds { array, index };
        self.checks.record(branch, fact, passed);
        Ok(())
    }

    /// `arrayOfNulls<T>(n)` and the sized `Array<T>(n)` constructor before its initializer runs.
    /// Zero is the right initial element for every kind Kotlin has here: zero, `false`, the NUL
    /// character, `0.0` and `null` are all zero bits, which is what the collector hands back.
    pub(super) fn new_array(&mut self, array: Ty, size: u32) -> Result<Option<Value>, Unsupported> {
        let descriptor = self.array_shape(array)?.descriptor;
        let length = self.coerce(size, Ty::Int)?;
        if self.terminated {
            return Ok(None);
        }
        let Some(length) = length else {
            return Err("an array size of no value".into());
        };
        let descriptor = self.data_address(descriptor);
        self.runtime_call(
            "kt_array_new",
            &[any(), Ty::Int],
            any(),
            &[descriptor, length],
        )
    }

    /// An array written out element by element — `arrayOf(a, b)`, and the array a `vararg`
    /// parameter is passed as. `reads_when_filled` is what common lowering recorded for
    /// kotlinc-native ([`krusty::ir::IrExpr::Vararg::spreads_read_when_filled`]).
    pub(super) fn vararg(
        &mut self,
        array: Ty,
        spreads: &[bool],
        elements: &[u32],
        reads_when_filled: bool,
    ) -> Result<Option<Value>, Unsupported> {
        let shape = self.array_shape(array)?;
        let spread = spreads.iter().any(|spread| *spread);

        // Elements first, then the allocation: an element that allocates must not leave a
        // half-built array for a collection to find. A SPREAD element is the array it spreads,
        // which crosses as a reference whatever the elements are. Where the literal reads its
        // spreads when filled, its elements are the ones it holds after the last element: a later
        // element that writes to an earlier spread array changes the result. Otherwise they are
        // the ones it holds when it is reached, so a spread that a later element could still
        // change is copied there; the copy is complete before the next element runs.
        let descriptor = self.data_address(shape.descriptor);
        let mut values = Vec::with_capacity(elements.len());
        for (position, (value, spread)) in elements.iter().zip(spreads).enumerate() {
            let stored = if *spread { any() } else { shape.stored };
            let Some(mut value) = self.coerce(*value, stored)? else {
                return Err("a `Unit` array element".into());
            };
            if self.terminated {
                return Ok(None);
            }
            if *spread && !reads_when_filled && position + 1 < elements.len() {
                value = self.spread_snapshot(descriptor, value)?;
            }
            values.push(value);
        }
        // With no spread the length is the element count, and every element has a known offset.
        // With one it is not: `f(a, *xs, b)` is as long as `xs` is, which only run time knows, so
        // the length is summed and the elements are placed at a running index rather than at a
        // constant.
        let length = match spread {
            false => self.builder.ins().iconst(types::I32, values.len() as i64),
            true => {
                let mut length = self.builder.ins().iconst(
                    types::I32,
                    spreads.iter().filter(|spread| !**spread).count() as i64,
                );
                for (value, spread) in values.iter().zip(spreads) {
                    if !*spread {
                        continue;
                    }
                    let spread = self
                        .builder
                        .ins()
                        .load(types::I32, trusted(), *value, LENGTH);
                    length = self.builder.ins().iadd(length, spread);
                }
                length
            }
        };
        let array = self
            .runtime_call(
                "kt_array_new",
                &[any(), Ty::Int],
                any(),
                &[descriptor, length],
            )?
            .expect("`kt_array_new` returns the array");
        let storage = self.array_storage(array, &shape)?;
        if !spread {
            for (index, value) in values.into_iter().enumerate() {
                let offset = ELEMENTS + (index as i64) * i64::from(shape.stride);
                self.builder
                    .ins()
                    .store(trusted(), value, storage, offset as i32);
            }
            return Ok(Some(array));
        }
        let mut at = self.builder.ins().iconst(types::I32, 0);
        for (value, spread) in values.into_iter().zip(spreads) {
            if *spread {
                at = self
                    .runtime_call(
                        "kt_array_copy_into",
                        &[any(), Ty::Int, any()],
                        Ty::Int,
                        &[array, at, value],
                    )?
                    .expect("`kt_array_copy_into` answers the next index");
                continue;
            }
            let offset = self.builder.ins().uextend(types::I64, at);
            let offset = self
                .builder
                .ins()
                .imul_imm_s(offset, i64::from(shape.stride));
            let address = self.builder.ins().iadd_imm_s(storage, ELEMENTS);
            let address = self.builder.ins().iadd(address, offset);
            self.builder.ins().store(trusted(), value, address, 0);
            at = self.builder.ins().iadd_imm_s(at, 1);
        }
        Ok(Some(array))
    }

    /// A copy of the array `source` spreads, with the literal's own element layout.
    fn spread_snapshot(&mut self, descriptor: Value, source: Value) -> Result<Value, Unsupported> {
        let length = self
            .builder
            .ins()
            .load(types::I32, trusted(), source, LENGTH);
        let copy = self
            .runtime_call(
                "kt_array_new",
                &[any(), Ty::Int],
                any(),
                &[descriptor, length],
            )?
            .expect("`kt_array_new` returns the array");
        let zero = self.builder.ins().iconst(types::I32, 0);
        self.runtime_call(
            "kt_array_copy_into",
            &[any(), Ty::Int, any()],
            Ty::Int,
            &[copy, zero, source],
        )?;
        Ok(copy)
    }

    /// Read one element. What comes out of memory is the ARRAY's element carrier, which is not
    /// always what the read produces: `Array<Int>` stores boxed elements, and a `for (i in a)` over
    /// it wants an `Int`. So the load is converted to the type the operation declares — the same
    /// boundary the JVM crosses with a `checkcast` and an `intValue()`.
    pub(super) fn array_get(
        &mut self,
        receiver: u32,
        index: u32,
        ret: Ty,
        check: IndexCheck,
    ) -> Result<Option<Value>, Unsupported> {
        let (array, shape) = self.array_of(receiver)?;
        let index = self.coerce(index, Ty::Int)?;
        if self.terminated {
            return Ok(None);
        }
        let Some(index) = index else {
            return Err("an array index of no value".into());
        };
        let address = self.checked_element_address(array, index, shape.stride, check)?;
        let clif = self
            .carrier(shape.stored)
            .clif()
            .expect("an element is never `Unit`");
        let value = self.builder.ins().load(clif, trusted(), address, 0);
        self.convert(value, Some(shape.stored), ret)
    }

    pub(super) fn array_set(
        &mut self,
        receiver: u32,
        index: u32,
        value: u32,
        check: IndexCheck,
    ) -> Result<Option<Value>, Unsupported> {
        let (array, shape) = self.array_of(receiver)?;
        let index = self.coerce(index, Ty::Int)?;
        let value = self.coerce(value, shape.stored)?;
        if self.terminated {
            return Ok(None);
        }
        let (Some(index), Some(value)) = (index, value) else {
            return Err("an array store of no value".into());
        };
        let address = self.checked_element_address(array, index, shape.stride, check)?;
        self.builder.ins().store(trusted(), value, address, 0);
        Ok(None)
    }

    pub(super) fn array_size(&mut self, receiver: u32) -> Result<Option<Value>, Unsupported> {
        let array = self.reference(receiver)?;
        if self.terminated {
            return Ok(None);
        }
        self.null_check(array)?;
        Ok(Some(self.builder.ins().load(
            types::I32,
            trusted(),
            array,
            LENGTH,
        )))
    }
}

#[cfg(test)]
mod tests {
    use cranelift_codegen::ir::{types, Function, InstBuilder, Opcode};
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};

    use super::element_offset;

    /// What computes the offset of an element `stride` wide, with the width of each result.
    fn scaling(stride: u32) -> Vec<(Opcode, types::Type)> {
        let mut function = Function::new();
        let mut context = FunctionBuilderContext::new();
        let mut builder = FunctionBuilder::new(&mut function, &mut context);
        let entry = builder.create_block();
        builder.switch_to_block(entry);
        let index = builder.ins().iconst(types::I32, 0x4000_0000);
        let offset = element_offset(&mut builder, index, stride);
        builder.ins().return_(&[offset]);

        function
            .layout
            .block_insts(entry)
            .map(|inst| (function.dfg.insts[inst].opcode(), inst))
            .filter(|(opcode, _)| !matches!(opcode, Opcode::Iconst | Opcode::Return))
            .map(|(opcode, inst)| {
                let result = function.dfg.first_result(inst);
                (opcode, function.dfg.value_type(result))
            })
            .collect()
    }

    /// The scaling must happen in 64 bits: scaled in 32, the offset wraps for an element beyond
    /// the first `2^31 / stride` of a large array, and the access would land before the array.
    #[test]
    fn element_offset_scales_after_widening() {
        for stride in [2, 4, 8] {
            assert_eq!(
                scaling(stride),
                [(Opcode::Uextend, types::I64), (Opcode::Ishl, types::I64)],
                "{stride}"
            );
        }
        assert_eq!(scaling(1), [(Opcode::Uextend, types::I64)]);
        assert_eq!(
            scaling(12),
            [(Opcode::Uextend, types::I64), (Opcode::Imul, types::I64)]
        );
    }
}
