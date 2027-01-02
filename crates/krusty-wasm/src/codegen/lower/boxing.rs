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

    /// Read the `ty` value out of the reference on the stack after asking its box: a reference
    /// of another class is a `ClassCastException`, as kotlinc-wasm throws for an erased result a
    /// call site reads as a primitive, never the payload of the wrong object.
    pub(super) fn unbox_tested(&mut self, ty: Ty) -> Result<(), Unsupported> {
        let form = self
            .boxed_form(ty)?
            .ok_or_else(|| format!("a reference read as a `{}` value", describe(ty)))?;
        let value = self.local(REFERENCE);
        self.code
            .local_tee(value)
            .ref_test(false, HeapType::Concrete(form.structure));
        self.throw_class_cast_unless()?;
        self.code.local_get(value);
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

impl Body<'_> {
    /// The erased reference beneath `f<T>()!!` when the declared result is a type parameter that
    /// the selected nullable substitution makes a numeric primitive, and this module reads it as
    /// the JVM does (`-Xfix-kotlinc-defects`). kotlinc-wasm checks the reference as the exact
    /// wrapper instead, which is the behavior
    /// [`krusty::kotlin_version::Quirk::GenericNumberAssertionChecksExactWrapper`] reproduces.
    pub(super) fn asserted_declaration_number(&self, expression: u32) -> Option<(u32, Ty)> {
        if self
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::GenericNumberAssertionChecksExactWrapper)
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
        primitive.is_numeric().then_some((*arg, primitive))
    }

    /// Read the non-null reference on the stack as the numeric `target` through `Number`: every
    /// numeric box converts to it as `Number.toX` does, and any other object throws the
    /// `ClassCastException` of the cast to `Number`.
    pub(super) fn number_read(&mut self, target: Ty) -> Result<(), Unsupported> {
        let carrier = scalar_carrier(target)?
            .ok_or_else(|| format!("a number read as a `{}` value", describe(target)))?;
        let value = self.local(REFERENCE);
        self.code.local_set(value);
        let mut open = 0;
        for source in [
            Ty::Byte,
            Ty::Short,
            Ty::Int,
            Ty::Long,
            Ty::Float,
            Ty::Double,
        ] {
            let form = self
                .boxed_form(source)?
                .ok_or_else(|| format!("a number read from a `{}` box", describe(source)))?;
            self.code
                .local_get(value)
                .ref_test(false, HeapType::Concrete(form.structure))
                .if_(BlockType::Value(carrier));
            self.code.local_get(value);
            form.emit_unbox(&mut self.code);
            crate::numeric_conversions::convert(&mut self.code, source, target)?;
            self.code.else_();
            open += 1;
        }
        self.code.i32_const(0);
        self.throw_class_cast_unless()?;
        self.code.unreachable();
        for _ in 0..open {
            self.code.end();
        }
        Ok(())
    }
}

/// The scalar carrier of `ty`, the one a box of `ty` stores; `None` for a type carried as a
/// reference or with no value.
fn scalar_carrier(ty: Ty) -> Result<Option<ValType>, Unsupported> {
    Ok(carrier(ty)?.filter(|value| !matches!(value, ValType::Ref { .. })))
}
