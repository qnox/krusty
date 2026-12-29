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
        // A substituted generic result can carry a value of another type. Check this read the
        // same way as a source cast, using the conversion the checked IR placed on the call.
        let declaration_result =
            op == IrTypeOp::ImplicitCoercion && self.ir.declaration_result_coercions.contains(&id);
        // A library member selected at its receiver's substitution still declares a type
        // parameter as its result. The call leaves that reference and this read tests it.
        if declaration_result
            && carrier(type_operand)?.is_some()
            && self.reads_declared_result(arg)?
        {
            self.emit_declared_result(arg)?;
        }
        let checked_read = declaration_result && self.carrier_of(arg)? == Some(REFERENCE);
        let checked_cast = matches!(op, IrTypeOp::Cast | IrTypeOp::CastNonNull);
        match op {
            _ if checked_cast && type_operand.non_null() == Ty::Nothing => {
                self.nothing_cast(arg, type_operand, null)
            }
            _ if (checked_cast || checked_read) && self.is_classifier_cast(type_operand) => {
                self.cast(arg, type_operand, null)
            }
            // `as Int` and `as Int?` on a reference check it against the primitive's box.
            // A value whose type is already that box takes the null behavior
            // [`NullOperand::of`] recorded for the unbox.
            _ if (checked_cast || checked_read) && self.is_primitive_cast(arg, type_operand) => {
                self.checked_primitive_cast(arg, type_operand, null)
            }
            _ if checked_read && self.boxed_value_class_structure(type_operand).is_some() => {
                self.checked_value_class_read(arg, type_operand, null)
            }
            _ if (checked_cast || (checked_read && check.function_interface.is_some()))
                && matches!(type_operand.non_null().kind(), TyKind::Fun(_)) =>
            {
                self.function_cast(arg, null, check)
            }
            IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf | IrTypeOp::SafeCast => {
                self.type_test(op, arg, type_operand)
            }
            IrTypeOp::ImplicitCoercion | IrTypeOp::Cast | IrTypeOp::CastNonNull => {
                self.coercion(id, op, arg, type_operand, null)
            }
        }
    }

    /// An erased reference read as a value class of this program is asked for its own class first:
    /// a value of another class is a `ClassCastException`, not an engine trap, and `null` is
    /// rejected as the operation recorded for a non-null target.
    fn checked_value_class_read(
        &mut self,
        arg: u32,
        target: Ty,
        null: NullOperand,
    ) -> Result<(), Unsupported> {
        let structure = self
            .boxed_value_class_structure(target)
            .ok_or("a read of a value class without its structure")?;
        self.value(arg, objects::any())?;
        let value = self.local(REFERENCE);
        self.code
            .local_tee(value)
            .ref_test(true, HeapType::Concrete(structure));
        self.throw_class_cast_unless()?;
        self.code.local_get(value);
        self.reject_null(REFERENCE, null)
    }

    /// Whether `call` is emitted at the type parameter its declaration returns, where its selected
    /// type is a different carrier: a call whose emitter converts its own result.
    fn reads_declared_result(&self, call: u32) -> Result<bool, Unsupported> {
        let Some(&declared) = self.ir.call_declared_ret.get(&call) else {
            return Ok(false);
        };
        Ok(declared.is_ty_param()
            && matches!(carrier(declared)?, Some(ValType::Ref { .. }))
            && self.carrier_of(call)? != Some(REFERENCE))
    }

    /// Emit `call`, a library member, at its declaration's result and leave that reference for
    /// the read that follows, which takes it from [`Body::value`]. Any other call is left to be
    /// evaluated where it is read.
    fn emit_declared_result(&mut self, call: u32) -> Result<(), Unsupported> {
        let node = self.ir.expr(call).clone();
        self.declared_reads.insert(call);
        match self.library_member_expression(call, &node) {
            Some(emitted) => {
                emitted?;
                self.emitted_operand = Some(call);
            }
            None => {
                self.declared_reads.remove(&call);
            }
        }
        Ok(())
    }

    /// A cast to `Nothing?` passes `null` alone, and one to `Nothing` passes nothing: every other
    /// value throws `ClassCastException`.
    fn nothing_cast(&mut self, arg: u32, target: Ty, null: NullOperand) -> Result<(), Unsupported> {
        self.value(arg, super::objects::any())?;
        let value = self.local(REFERENCE);
        self.code.local_tee(value);
        self.code.ref_is_null();
        self.throw_class_cast_unless()?;
        self.code.local_get(value);
        self.reject_null(REFERENCE, null)?;
        if target == Ty::Nothing {
            self.code.unreachable();
        }
        Ok(())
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
                    self.checked_primitive_cast(arg, type_operand, null)
                }
            }
            // A type parameter written with a scalar bound (`T : X where X : UInt`) is a box of
            // that bound's class at run time, though the checked read names the bound's carrier
            // (`Int` for `UInt`). The box is the bound's own, so it is read at the bound.
            Some(target)
                if op == IrTypeOp::ImplicitCoercion
                    && self
                        .scalar_bound_of(arg)?
                        .is_some_and(|bound| carrier(bound).ok().flatten() == Some(target)) =>
            {
                let bound = self
                    .scalar_bound_of(arg)?
                    .expect("a scalar bound was just found");
                self.value(arg, bound)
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

    /// The scalar class a type-parameter-typed `arg` is bounded by, among the complete bounds its
    /// declaration was written with (following a bound that is itself a type parameter).
    fn scalar_bound_of(&self, arg: u32) -> Result<Option<Ty>, Unsupported> {
        let Some(ty) = self.type_of(arg)? else {
            return Ok(None);
        };
        Ok(crate::boxes::scalar_class_bound(self.ir, ty))
    }
}
