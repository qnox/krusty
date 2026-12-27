//! Conversion of a value already on the Wasm stack to the type its use selected.

use super::*;

impl Body<'_> {
    /// Convert the value already on the Wasm stack from its emitted declaration type to the type
    /// the checked use selected. Dependency bodies in particular retain a declaration type
    /// parameter while an independently analyzed caller sees its concrete substitution.
    pub(super) fn coerce_emitted_value(
        &mut self,
        source_ty: Ty,
        target_ty: Ty,
    ) -> Result<(), Unsupported> {
        let source = source_ty;
        let target = target_ty;
        let Some(target) = carrier(target)? else {
            if carrier(source)?.is_some() {
                self.code.drop_();
            }
            return Ok(());
        };
        let Some(source) = carrier(source)? else {
            if source == Ty::Unit && target == REFERENCE {
                let unit = self.runtime.unit_object(self.module);
                self.code.global_get(unit);
                return Ok(());
            }
            return Err("a `Unit` value where a value is expected".to_string());
        };
        if source == target {
            // A value class travels as the object of its own class: an erased reference read as
            // one is asked first.
            if source == REFERENCE
                && source_ty.non_null() != target_ty.non_null()
                && !self.narrows_unchecked
            {
                if let Some(structure) = self.boxed_value_class_structure(target_ty) {
                    let heap = HeapType::Concrete(structure);
                    self.keep_reference_that(|body| {
                        body.code.ref_test(true, heap);
                        Ok(())
                    })?;
                }
            }
            if source == REFERENCE
                && source_ty.non_null().is_ty_param()
                && !self.narrows_unchecked
                && self.is_classifier_cast(target_ty)
            {
                // An erased value read as a class of the program is asked for its layout first.
                if let Some(structure) = self.class_structure(target_ty.non_null())? {
                    self.keep_reference_that(|body| {
                        body.code.ref_test(true, HeapType::Concrete(structure));
                        Ok(())
                    })?;
                }
            }
            // An `Int` stored where a `Byte`, `Short` or `Char` is declared (`b++` on a `Byte`)
            // wraps to that width. `UByte` and `UShort` keep their low bits on the same carrier.
            numeric_conversions::fit(&mut self.code, source_ty, target_ty);
            return Ok(());
        }
        if let (ValType::Ref { .. }, ValType::Ref { heap, .. }) = (source, target) {
            // The frontend checked the value is of the target type: a `String` read as `Any`
            // needs nothing, and one read back from an `Any` (a smart cast, a type parameter's
            // value) is cast to the runtime's string.
            if target != REFERENCE {
                // An erased reference read as `String` or as a class of its own layout, a value
                // class's box among them, is asked first, as kotlinc-wasm asks it: a value of
                // another class is a `ClassCastException`, not an engine trap.
                if self.narrows_unchecked {
                    // kotlinc-wasm narrows an erased operand it did not declare with a type
                    // parameter by its representation only: a wrong class traps in the cast below.
                } else if source == REFERENCE && target_ty.non_null() == Ty::String {
                    self.keep_reference_that(|body| body.reference_type_test(Ty::String, true))?;
                } else if source == REFERENCE && matches!(heap, HeapType::Concrete(_)) {
                    self.keep_reference_that(|body| {
                        body.code.ref_test(true, heap);
                        Ok(())
                    })?;
                }
                self.code.ref_cast(true, heap);
            }
            return Ok(());
        }
        match (source, target) {
            (ValType::Ref { .. }, _) if self.narrows_unchecked => return self.unbox(target_ty),
            (ValType::Ref { .. }, _) => return self.unbox_tested(target_ty),
            (_, ValType::Ref { .. }) if target == REFERENCE => return self.box_value(source_ty),
            _ => {}
        }
        match (rank(source), rank(target)) {
            (Some(from), Some(to)) if from < to => {
                numeric_conversions::widen(&mut self.code, source, target);
                Ok(())
            }
            _ => Err(format!(
                "a value carried as {source:?} where {target:?} is expected"
            )),
        }
    }

    /// Leave the reference on top of the stack as it is once it passes `test`, which takes a copy
    /// of it and leaves the answer: a reference that fails is a `ClassCastException`.
    fn keep_reference_that(
        &mut self,
        test: impl FnOnce(&mut Self) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        let value = self.local(REFERENCE);
        self.code.local_tee(value);
        test(self)?;
        self.throw_class_cast_unless()?;
        self.code.local_get(value);
        Ok(())
    }
}
