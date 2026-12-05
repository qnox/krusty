//! The contents comparison an annotation instance makes of an array member.
//!
//! An annotation instance's `equals` compares an array member by its contents, as
//! `Arrays.equals` does on the JVM and `contentEquals` on the other targets: two null arrays are
//! equal, a null and a non-null one are not, and two arrays are equal when they have one length
//! and equal elements in order. A floating element compares by its canonical bits (so a NaN
//! equals a NaN and `0.0` differs from `-0.0`); a reference element compares through its own
//! `equals`, with `null` equal to `null` only.

use krusty::backend::class_tables::AnyMember;

use super::generated_members::Operand;
use super::*;

impl Body<'_> {
    /// Push whether the array property values `left` and `right`, declared of array type `ty`, hold
    /// equal contents.
    pub(in super::super) fn generated_array_content_equals(
        &mut self,
        left: Operand,
        right: Operand,
        ty: Ty,
    ) -> Result<(), Unsupported> {
        let array = ty.non_null();
        let (form, stored) = self.array_form(array)?;
        let reference = array.is_reference_array();
        if reference {
            let element = array
                .array_read_elem()
                .ok_or_else(|| "a reference array with no readable element type".to_string())?;
            if self.may_reach_unrealized(element, AnyMember::Equals)? {
                return Err("`kotlin.Any.equals`'s identity comparison".to_string());
            }
        } else if !matches!(
            carrier(stored)?,
            Some(ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64)
        ) {
            return Err(format!(
                "the content comparison of a `{}` property",
                describe(ty)
            ));
        }
        let object = HeapType::Concrete(form.object);
        let holders = [
            self.local(ValType::nullable(form.object)),
            self.local(ValType::nullable(form.object)),
        ];
        let elements = [
            self.local(ValType::reference(form.storage)),
            self.local(ValType::reference(form.storage)),
        ];
        let index = self.local(ValType::I32);
        for (operand, holder) in [(left, holders[0]), (right, holders[1])] {
            self.push_operand(operand, ty)?;
            self.code.ref_cast(true, object).local_set(holder);
        }
        self.code.block(BlockType::Value(ValType::I32));
        // A null array equals only a null array.
        self.code
            .local_get(holders[0])
            .ref_is_null()
            .if_(BlockType::Empty)
            .local_get(holders[1])
            .ref_is_null()
            .br(1)
            .end()
            .local_get(holders[1])
            .ref_is_null()
            .if_(BlockType::Empty)
            .i32_const(0)
            .br(1)
            .end();
        for (holder, elements) in holders.into_iter().zip(elements) {
            self.code
                .local_get(holder)
                .ref_as_non_null()
                .struct_get(form.object, super::STORAGE_FIELD)
                .local_set(elements);
        }
        self.code
            .local_get(elements[0])
            .array_len()
            .local_get(elements[1])
            .array_len()
            .op(NE32)
            .if_(BlockType::Empty)
            .i32_const(0)
            .br(1)
            .end()
            .i32_const(0)
            .local_set(index)
            .block(BlockType::Empty)
            .loop_(BlockType::Empty)
            .local_get(index)
            .local_get(elements[0])
            .array_len()
            .op(GE_S32)
            .br_if(1);
        for values in elements {
            self.code.local_get(values).local_get(index);
            match form.read {
                ElementRead::Plain => {
                    self.code.array_get(form.storage);
                }
                ElementRead::Signed => {
                    self.code.array_get_s(form.storage);
                }
                ElementRead::Unsigned => {
                    self.code.array_get_u(form.storage);
                }
            }
            if !reference {
                self.runtime.hashing.emit_float_bits(&mut self.code, stored);
            }
        }
        if reference {
            self.code.call(self.runtime.object_equals);
        } else {
            self.code.op(match carrier(stored)? {
                Some(ValType::I64) => EQ64,
                _ if matches!(stored, Ty::Double) => EQ64,
                _ => EQ32,
            });
        }
        // The first differing element ends the comparison with `false`.
        self.code
            .op(EQZ32)
            .if_(BlockType::Empty)
            .i32_const(0)
            .br(3)
            .end()
            .local_get(index)
            .i32_const(1)
            .op(ADD32)
            .local_set(index)
            .br(0)
            .end()
            .end()
            .i32_const(1)
            .end();
        Ok(())
    }
}
