//! Compiler-selected operations realized directly by Wasm lowering.
//!
//! Common IR supplies the selected operation identity and checked operands. This module owns only
//! their WasmGC representation; it never recovers a declaration from source spelling.

use super::*;

/// A closed target operation, shared by dependency-root admission and ordinary-call emission.
/// Frozen provider facts, not a callable spelling, grant this realization.
pub(super) fn member_operation(
    operation: krusty::libraries::CompilerIntrinsic,
) -> Option<IrIntrinsic> {
    match operation {
        krusty::libraries::CompilerIntrinsic::StringGet => Some(IrIntrinsic::StringGet),
        // A forwarder that delegates `CharSequence` to a `String` calls the getter as it stands.
        krusty::libraries::CompilerIntrinsic::StringLength => Some(IrIntrinsic::StringLength),
        // `toString` of a primitive or `Any?` is the string a template makes of its operand.
        krusty::libraries::CompilerIntrinsic::NullableAnyToString => {
            Some(IrIntrinsic::NullableAnyToString {
                inline_dependency: None,
            })
        }
        // The stdlib's comparison over the carrier of an unsigned class orders the unsigned
        // values those carriers hold.
        krusty::libraries::CompilerIntrinsic::UnsignedCompare { carrier } => {
            let operand = match carrier {
                Ty::Int => Ty::UInt,
                Ty::Long => Ty::ULong,
                _ => return None,
            };
            Some(IrIntrinsic::UnsignedCompare { operand })
        }
        _ => None,
    }
}

/// The call frame `operation` realizes: a mismatched frame is not the authenticated declaration.
pub(super) fn call_frame(
    operation: IrIntrinsic,
    params: &[Ty],
    ret: Ty,
    defaults: &[u32],
    extension: Option<u32>,
) -> Result<(), Unsupported> {
    match operation {
        IrIntrinsic::UnsignedCompare { operand } => {
            let carrier = if operand == Ty::ULong {
                Ty::Long
            } else {
                Ty::Int
            };
            if params == [carrier, carrier]
                && ret == Ty::Int
                && defaults.is_empty()
                && extension.is_none()
            {
                Ok(())
            } else {
                Err("an authenticated unsigned comparison with a mismatched call frame".into())
            }
        }
        IrIntrinsic::NullableAnyToString { .. } => {
            let member = params.is_empty() && extension.is_none();
            let extension_form = params.len() == 1 && extension == Some(0);
            if (member || extension_form) && ret == Ty::String && defaults.is_empty() {
                Ok(())
            } else {
                Err("an authenticated `toString` with a mismatched call frame".into())
            }
        }
        IrIntrinsic::StringLength => {
            if params.is_empty() && ret == Ty::Int && defaults.is_empty() && extension.is_none() {
                Ok(())
            } else {
                Err("an authenticated `String.length` with a mismatched call frame".into())
            }
        }
        _ => string_get_frame(params, ret, defaults, extension),
    }
}

pub(super) fn string_get_frame(
    params: &[Ty],
    ret: Ty,
    defaults: &[u32],
    extension: Option<u32>,
) -> Result<(), Unsupported> {
    if params == [Ty::Int] && ret == Ty::Char && defaults.is_empty() && extension.is_none() {
        Ok(())
    } else {
        Err("an authenticated string read with a mismatched call frame".into())
    }
}

impl Body<'_> {
    pub(super) fn intrinsic(
        &mut self,
        operation: IrIntrinsic,
        receiver: Option<u32>,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        match operation {
            IrIntrinsic::ArrayGet {
                element_null_is_class_cast,
                index: check,
            } => {
                let (Some(receiver), [index]) = (receiver, args) else {
                    return Err("an array read with malformed operands".into());
                };
                self.array_get(receiver, *index, element_null_is_class_cast.wasm, check)
            }
            IrIntrinsic::ArraySet { index: check } => {
                let (Some(receiver), [index, value]) = (receiver, args) else {
                    return Err("an array store with malformed operands".into());
                };
                self.array_set(receiver, *index, *value, check)
            }
            IrIntrinsic::ArraySize => {
                let (Some(receiver), []) = (receiver, args) else {
                    return Err("a malformed array length read".into());
                };
                self.array_size(receiver)
            }
            IrIntrinsic::PrimitiveCompare { operand, .. } => {
                let (lhs, rhs) = match (receiver, args) {
                    (None, [lhs, rhs]) => (*lhs, *rhs),
                    (Some(lhs), [rhs]) => (lhs, *rhs),
                    _ => return Err("`compareTo` with an unexpected operand shape".to_string()),
                };
                self.compare(operand, lhs, rhs)
            }
            IrIntrinsic::UnsignedCompare { operand } => {
                let (None, [lhs, rhs]) = (receiver, args) else {
                    return Err("an unsigned comparison with unexpected operands".to_string());
                };
                self.unsigned_compare(operand, *lhs, *rhs)
            }
            IrIntrinsic::StringLength => {
                let (Some(receiver), []) = (receiver, args) else {
                    return Err("a malformed `String.length` read".to_string());
                };
                self.string_storage(receiver)?;
                self.code.array_len();
                Ok(())
            }
            IrIntrinsic::StringGet => {
                let (Some(receiver), [index]) = (receiver, args) else {
                    return Err("a malformed string read".to_string());
                };
                // Kotlin's `String.get` throws for an index outside the string, whatever the
                // array bounds policy.
                let (chars, offset) = (
                    self.local(ValType::reference(self.runtime.chars)),
                    self.local(ValType::I32),
                );
                self.string_storage(receiver)?;
                self.code.local_set(chars);
                self.value(*index, Ty::Int)?;
                self.code.local_tee(offset).local_get(chars).array_len();
                self.throw_unless_index_below()?;
                self.code
                    .local_get(chars)
                    .local_get(offset)
                    .array_get_u(self.runtime.chars);
                Ok(())
            }
            IrIntrinsic::UnsignedToString { source } => {
                let (Some(receiver), []) = (receiver, args) else {
                    return Err("an unsigned string conversion with malformed operands".into());
                };
                self.unsigned_string_of(receiver, source)
            }
            // `Any?.toString()` is the string a template makes of its operand.
            IrIntrinsic::NullableAnyToString { .. } => {
                let value = match (receiver, args) {
                    (None, [value]) => *value,
                    (Some(value), []) => value,
                    _ => return Err("a malformed `toString` call".to_string()),
                };
                self.string_of(value)
            }
            IrIntrinsic::GeneratedPropertyHash { ty } => {
                let (None, [value]) = (receiver, args) else {
                    return Err("a malformed generated property hash".to_string());
                };
                self.generated_property_hash(Operand::Expression(*value), ty)
            }
            IrIntrinsic::GeneratedPropertyEquals { ty } => {
                let (None, [left, right]) = (receiver, args) else {
                    return Err("a malformed generated property comparison".to_string());
                };
                self.generated_property_equals(
                    Operand::Expression(*left),
                    Operand::Expression(*right),
                    ty,
                )
            }
            IrIntrinsic::GeneratedPropertyArrayToString { ty } => {
                let (None, [value]) = (receiver, args) else {
                    return Err("a malformed generated array rendering".to_string());
                };
                self.generated_array_to_string(Operand::Expression(*value), ty)
            }
            IrIntrinsic::Ieee754Equals { operand } => {
                let (None, [left, right]) = (receiver, args) else {
                    return Err("a malformed IEEE floating-point equality".into());
                };
                self.ieee_equality(operand, *left, *right)
            }
            other => Err(format!("a call to the intrinsic {other:?}")),
        }
    }

    /// Whether `target` is a string's `length`, by its getter's provider realization.
    pub(super) fn is_string_length_property(
        &self,
        target: krusty::fir::ExternalPropertyId,
    ) -> bool {
        self.callables
            .property(target)
            .and_then(|property| self.callables.callable(property.getter))
            .is_some_and(|getter| {
                getter.compiler_operation()
                    == Some(krusty::backend::BackendCompilerIntrinsic::StringLength)
            })
    }

    /// Leave the selected String receiver's UTF-16 storage array on the stack.
    pub(super) fn string_storage(&mut self, receiver: u32) -> Result<(), Unsupported> {
        self.value(receiver, Ty::String)?;
        self.code
            .ref_as_non_null()
            .struct_get(self.runtime.string, 0);
        Ok(())
    }

    /// `a.compareTo(b)` on two integral or floating values: `-1`, `0` or `1`. A floating value is
    /// ordered as `Float.compare`/`Double.compare` order it: a total order with `-0.0` below `0.0`
    /// and every `NaN` equal to and above all else.
    fn compare(&mut self, operand: Ty, lhs: u32, rhs: u32) -> Result<(), Unsupported> {
        ordinary_numeric_carrier(operand)?;
        let key = crate::builtin_order::order_key(operand)
            .ok_or_else(|| format!("`compareTo` on `{}`", describe(operand)))?;
        let left = self.local(key);
        let right = self.local(key);
        for (operand_id, local) in [(lhs, left), (rhs, right)] {
            self.value(operand_id, operand)?;
            crate::builtin_order::store_order_key(
                &mut self.code,
                &self.runtime.hashing,
                operand,
                local,
            );
        }
        crate::builtin_order::emit_key_order(&mut self.code, key, left, right);
        Ok(())
    }

    /// The normalized selected `UInt`/`ULong` ordering, as `-1`, `0`, or `1`.
    fn unsigned_compare(&mut self, operand: Ty, lhs: u32, rhs: u32) -> Result<(), Unsupported> {
        let value = crate::builtin_order::unsigned_carrier(operand)
            .ok_or_else(|| format!("an unsigned comparison of `{}`", describe(operand)))?;
        let left = self.local(value);
        let right = self.local(value);
        self.value(lhs, operand)?;
        self.code.local_set(left);
        self.value(rhs, operand)?;
        self.code.local_set(right);
        crate::builtin_order::emit_unsigned_order(&mut self.code, value, left, right);
        Ok(())
    }
}

mod floating_equality;
#[cfg(test)]
mod tests;
