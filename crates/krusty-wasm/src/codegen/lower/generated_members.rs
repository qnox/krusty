//! The per-property operations of generated `equals` and `hashCode`.
//!
//! Common lowering builds a data class's (or a value class's) generated members and leaves each
//! property's comparison and hash as one selected operation over its declared type. This module
//! realizes them by the property's Wasm representation, under the rules `super::super::super::hashing`
//! states.

use krusty::backend::class_tables::AnyMember;
use krusty::types::TyKind;

use super::objects::any;
use super::*;

/// The non-null `Unit` type, in its scalar or its classifier spelling.
fn is_unit(ty: Ty) -> bool {
    ty == Ty::Unit || matches!(ty.kind(), TyKind::Obj(name, _) if name == krusty::types::wk::unit())
}

#[cfg(test)]
mod tests;

/// Where a generated member reads a property value from: an IR expression of the checked body, or
/// a local a synthesized member body already holds it in.
#[derive(Clone, Copy)]
pub(super) enum Operand {
    Expression(u32),
    Local(u32),
}

impl Body<'_> {
    /// Push `operand`, read as a `ty`.
    pub(super) fn push_operand(&mut self, operand: Operand, ty: Ty) -> Result<(), Unsupported> {
        match operand {
            Operand::Expression(id) => self.value(id, ty),
            Operand::Local(local) => {
                self.code.local_get(local);
                Ok(())
            }
        }
    }

    /// Evaluate `operand` for its effects only.
    fn operand_statement(&mut self, operand: Operand) -> Result<(), Unsupported> {
        match operand {
            Operand::Expression(id) => self.statement(id),
            Operand::Local(_) => Ok(()),
        }
    }

    /// Push the hash of property value `value`, declared of type `ty`.
    pub(super) fn generated_property_hash(
        &mut self,
        value: Operand,
        ty: Ty,
    ) -> Result<(), Unsupported> {
        if ty.non_null().is_array() {
            // kotlinc hashes an array property by its CONTENTS, not by the array's identity.
            return self.generated_array_hash(value, ty);
        }
        // `Unit` has one instance. Its hash is that instance's fixed identity hash, whether the
        // property is spelled as the scalar or as `kotlin.Unit`. Another class in the file may
        // still inherit `Any.hashCode`; that does not make this property's hash a virtual call.
        if is_unit(ty.non_null()) {
            self.operand_statement(value)?;
            self.code.i32_const(crate::hashing::UNIT_HASH);
            return Ok(());
        }
        match carrier(ty)? {
            Some(carried) if carried == STRING => {
                self.push_operand(value, ty)?;
                self.code.call(self.runtime.hashing.string_hash);
            }
            // An object or a nullable primitive's box, through its table. `Nothing` has no value.
            Some(ValType::Ref { .. }) | None => {
                if self.may_reach_unrealized(ty, AnyMember::HashCode)? {
                    return Err("a `hashCode` reaching a runtime object with no hash".to_string());
                }
                self.push_operand(value, any())?;
                self.code.call(self.runtime.hashing.hash_code);
            }
            Some(_) => {
                self.push_operand(value, ty)?;
                if !self.runtime.hashing.emit_scalar_hash(&mut self.code, ty) {
                    return Err(format!("the hash of a `{}` property", describe(ty)));
                }
            }
        }
        Ok(())
    }

    /// Push whether property values `left` and `right`, declared of type `ty`, are equal.
    pub(super) fn generated_property_equals(
        &mut self,
        left: Operand,
        right: Operand,
        ty: Ty,
    ) -> Result<(), Unsupported> {
        match carrier(ty)? {
            // `Unit` has one value, so two of them are equal once both have been evaluated.
            None => {
                self.operand_statement(left)?;
                self.operand_statement(right)?;
                self.code.i32_const(1);
            }
            Some(carried) if carried == STRING => {
                self.push_operand(left, ty)?;
                self.push_operand(right, ty)?;
                self.code.call(self.runtime.string_equals);
            }
            // Array wrappers keep identity equality; classes use their selected `equals` slot.
            Some(ValType::Ref { .. }) => {
                self.push_operand(left, any())?;
                self.push_operand(right, any())?;
                self.code.call(self.runtime.object_equals);
            }
            Some(ValType::F32 | ValType::F64) => {
                for operand in [left, right] {
                    self.push_operand(operand, ty)?;
                    self.runtime.hashing.emit_float_bits(&mut self.code, ty);
                }
                self.code.op(if ty.non_null() == Ty::Float {
                    EQ32
                } else {
                    EQ64
                });
            }
            Some(ValType::I64) => {
                self.push_operand(left, ty)?;
                self.push_operand(right, ty)?;
                self.code.op(EQ64);
            }
            Some(_) => {
                self.push_operand(left, ty)?;
                self.push_operand(right, ty)?;
                self.code.op(EQ32);
            }
        }
        Ok(())
    }
}
