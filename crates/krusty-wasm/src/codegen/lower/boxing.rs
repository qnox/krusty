//! Boxing and unboxing a scalar where a use carries it as a reference (see
//! `crate::boxes`).

use super::exceptions::NullOperand;
use super::objects::any;
use super::*;

impl Body<'_> {
    /// Box the `ty` value on the stack.
    pub(super) fn box_value(&mut self, ty: Ty) -> Result<(), Unsupported> {
        let value = scalar_carrier(ty)?
            .ok_or_else(|| format!("a `{}` value carried as a reference", describe(ty)))?;
        let form = self
            .runtime
            .box_form(self.module, ty, value)?
            .ok_or_else(|| format!("a `{}` value carried as a reference", describe(ty)))?;
        let scratch = match form.needs_scratch() {
            true => Some(self.local(value)),
            false => None,
        };
        form.emit_box(&mut self.code, scratch);
        Ok(())
    }

    /// The box of the scalar `ty`'s values, declared on first use; `None` for a type carried as a
    /// reference.
    pub(super) fn boxed_form(
        &mut self,
        ty: Ty,
    ) -> Result<Option<crate::boxes::BoxForm>, Unsupported> {
        Ok(match scalar_carrier(ty)? {
            Some(value) => self.runtime.box_form(self.module, ty, value)?,
            None => None,
        })
    }

    /// Read the `ty` value out of the box the frontend checked the reference on the stack is.
    pub(super) fn unbox(&mut self, ty: Ty) -> Result<(), Unsupported> {
        let form = self
            .boxed_form(ty)?
            .ok_or_else(|| format!("a reference read as a `{}` value", describe(ty)))?;
        form.emit_unbox(&mut self.code);
        Ok(())
    }

    /// Check the box before reading a primitive. A wrong box throws a class cast exception.
    /// A non-null primitive target also rejects null according to the checked cast's profile.
    /// Nullable targets keep the checked reference instead of unboxing it.
    pub(super) fn checked_primitive_cast(
        &mut self,
        arg: u32,
        target: Ty,
        null: NullOperand,
    ) -> Result<(), Unsupported> {
        let nullable = matches!(target.kind(), TyKind::Nullable(_));
        let scalar = target.non_null();
        let form = self
            .boxed_form(scalar)?
            .ok_or_else(|| format!("a reference cast to a `{}` value", describe(target)))?;
        self.value(arg, any())?;
        // A nullable-primitive unbox that still reproduces the Wasm defect reads through null.
        if null == NullOperand::Traps {
            return self.unbox(scalar);
        }
        if !nullable && null != NullOperand::ClassCast {
            self.require_nonnull_reference(REFERENCE)?;
        }
        let value = self.local(REFERENCE);
        self.code
            .local_tee(value)
            .ref_test(nullable, HeapType::Concrete(form.structure));
        self.throw_class_cast_unless()?;
        self.code.local_get(value);
        if !nullable {
            form.emit_unbox(&mut self.code);
        }
        Ok(())
    }
}

/// The scalar carrier of `ty`, the one a box of `ty` stores; `None` for a type carried as a
/// reference or with no value.
fn scalar_carrier(ty: Ty) -> Result<Option<ValType>, Unsupported> {
    Ok(carrier(ty)?.filter(|value| !matches!(value, ValType::Ref { .. })))
}

impl Body<'_> {
    /// The erased call result beneath `f<T>()!!` when the selected nullable substitution is a
    /// numeric primitive and the file asks for the JVM's read of it
    /// ([`krusty::kotlin_version::Quirk::GenericNumberAssertionChecksItsWrapper`]): the
    /// assertion consumes the call's reference directly. The intermediate nullable wrapper was
    /// never stored or cast by the program, so its box is not asked for.
    pub(super) fn asserted_declaration_number(&self, expression: u32) -> Option<(u32, Ty)> {
        if self.ir.generic_number_assertion_checks_wrapper.wasm
            || !self.ir.declaration_result_coercions.contains(&expression)
        {
            return None;
        }
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(expression)
        else {
            return None;
        };
        let primitive = type_operand.nullable_primitive()?;
        let recorded = self.ir.call_declared_ret.get(arg).copied();
        let declared = match recorded {
            Some(recorded) if recorded.non_null().is_ty_param() => Some(recorded),
            _ => self.ir.erased_inline_declaration_type(*arg).or(recorded),
        };
        (primitive.is_numeric()
            && declared.is_some_and(|declared| declared.non_null().is_ty_param()))
        .then_some((*arg, primitive))
    }

    /// Replace the non-null reference on the stack with it read as a `target` number, through
    /// `Number.toX`: the builtin number boxes hold the value in their own carrier, which converts
    /// as Kotlin's conversion of that number does. A reference that is no number is a
    /// `ClassCastException`.
    pub(super) fn read_number(&mut self, target: Ty) -> Result<(), Unsupported> {
        let result = scalar_carrier(target)?
            .ok_or_else(|| format!("a reference read as a `{}` number", describe(target)))?;
        let value = self.local(REFERENCE);
        self.code.local_set(value);
        self.code.block(BlockType::Value(result));
        for kind in [
            Ty::Byte,
            Ty::Short,
            Ty::Int,
            Ty::Long,
            Ty::Float,
            Ty::Double,
        ] {
            let form = self
                .boxed_form(kind)?
                .ok_or_else(|| format!("a `{}` number box", describe(kind)))?;
            self.code
                .local_get(value)
                .ref_test(false, HeapType::Concrete(form.structure))
                .if_(BlockType::Empty)
                .local_get(value);
            form.emit_unbox(&mut self.code);
            crate::numeric_conversions::convert(&mut self.code, kind, target)?;
            self.code.br(1).end();
        }
        // No builtin number box holds it: the program's value is not a `kotlin.Number`.
        self.code.i32_const(0);
        self.throw_class_cast_unless()?;
        self.code.unreachable().end();
        Ok(())
    }
}
