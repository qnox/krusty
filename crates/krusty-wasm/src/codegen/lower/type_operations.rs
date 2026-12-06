//! `is`, `as`, `as?` and the coercions common lowering inserts.
//!
//! A cast to a class, a primitive or a function type asks the object; any other cast or coercion
//! is a representation change of the value. What a cast checks beyond its operator, the function
//! interface it asks for and how it rejects `null`, is what common lowering recorded on the
//! operation for Kotlin/Wasm ([`krusty::ir::IrTypeCheck`]).

use super::exceptions::NullOperand;
use super::*;
use krusty::ir::IrTypeCheck;

impl Body<'_> {
    /// The type operation `id`, `op` of `arg` against `type_operand`.
    pub(super) fn type_operation(
        &mut self,
        id: u32,
        op: IrTypeOp,
        arg: u32,
        type_operand: Ty,
        check: IrTypeCheck,
    ) -> Result<(), Unsupported> {
        let null = NullOperand::of(op, check);
        match op {
            IrTypeOp::Cast | IrTypeOp::CastNonNull if self.is_classifier_cast(type_operand) => {
                self.cast(arg, type_operand, null)
            }
            // `as Int` and `as Int?` on a reference check it against the primitive's box.
            // Unboxing a value that is already that box (`Int? as Int`) reads through a null
            // while the Wasm defect is reproduced, and throws the JVM's NullPointerException
            // once it is fixed.
            IrTypeOp::Cast | IrTypeOp::CastNonNull
                if check.null_unbox_traps
                    || self.is_nullable_primitive_unbox(arg, type_operand) =>
            {
                self.nullable_primitive_unbox(arg, type_operand, check.null_unbox_traps)
            }
            IrTypeOp::Cast | IrTypeOp::CastNonNull if self.is_primitive_cast(arg, type_operand) => {
                self.checked_primitive_cast(arg, type_operand)
            }
            IrTypeOp::Cast | IrTypeOp::CastNonNull
                if matches!(type_operand.non_null().kind(), TyKind::Fun(_)) =>
            {
                self.function_cast(arg, null, check)
            }
            IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf | IrTypeOp::SafeCast => {
                self.type_test(id, op, arg, type_operand)
            }
            IrTypeOp::ImplicitCoercion | IrTypeOp::Cast | IrTypeOp::CastNonNull => {
                self.coercion(id, op, arg, type_operand, null)
            }
        }
    }

    /// Whether `as` of `arg` to `target` unboxes a value whose type is already that nullable
    /// primitive.
    fn is_nullable_primitive_unbox(&self, arg: u32, target: Ty) -> bool {
        target.boxed_ref().is_some()
            && self
                .type_of(arg)
                .ok()
                .flatten()
                .is_some_and(|source| source.is_nullable() && source.non_null() == target)
    }

    /// A cast to a non-null type is the cast to its nullable form, then a null check: `as String`
    /// on an `Any` reads the reference as the runtime's string and rejects `null`, as a cast to a
    /// class or an interface does. A coercion converts the value's representation.
    fn coercion(
        &mut self,
        id: u32,
        op: IrTypeOp,
        arg: u32,
        type_operand: Ty,
        null: NullOperand,
    ) -> Result<(), Unsupported> {
        let source = self.carrier_of(arg)?;
        // The checker widens a mixed operator's operand to the type the selected operator takes
        // (`Int.plus(Long)` reads its receiver as a `Long`); only the instruction is this
        // generator's. A source `as` never converts a number.
        let widens = |target: ValType| {
            op == IrTypeOp::ImplicitCoercion
                && source
                    .and_then(rank)
                    .zip(rank(target))
                    .is_some_and(|(from, to)| from < to)
        };
        match carrier(type_operand)? {
            // A coercion to `Unit` discards the value.
            None => self.statement(arg),
            Some(target) if widens(target) => self.value(arg, type_operand),
            Some(target)
                if source.is_some_and(|source| {
                    source != target
                        && !matches!(target, ValType::Ref { .. })
                        && !(op == IrTypeOp::ImplicitCoercion
                            && (rank(source).is_none() || rank(target).is_none()))
                }) =>
            {
                // A source `as` never converts a number: the value is boxed and checked against
                // the target's box, which throws the `ClassCastException` (`(this as Double)` on
                // a `Long`).
                if op == IrTypeOp::ImplicitCoercion {
                    self.numeric_narrowing(arg, type_operand)
                } else {
                    self.checked_primitive_cast(arg, type_operand)
                }
            }
            Some(target) => {
                // The checked cast dispatch above handles class, function and nullable scalar
                // checks. An erased reference target uses ordinary boxing when the operand is
                // still a scalar, just like any other use of that carrier.
                self.value(arg, type_operand)?;
                if matches!(target, ValType::Ref { .. }) {
                    self.reject_null(target, null)?;
                }
                // An inline expansion keeps the declaration type parameter a coercion names while
                // its checked result is the call's substitution; the value is read at that type
                // from here on. A cast to a type parameter bounded by a primitive is tested and
                // read at the bound, while its checked result is the type parameter, carried as
                // every erased value is.
                if let Some(result) = self.type_of(id)? {
                    if result != type_operand && carrier(result)? != Some(target) {
                        self.coerce_emitted_value(type_operand, result)?;
                    }
                }
                Ok(())
            }
        }
    }
}
