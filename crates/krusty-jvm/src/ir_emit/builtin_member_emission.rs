//! JVM realization of backend-neutral builtin member operations.

use super::*;

impl Emitter<'_> {
    /// An `Array<T>` member, its own or inherited from `Any`, receives `[Ljava/lang/Object;`.
    /// kotlinc coerces the dispatch receiver to that type, which casts an array of arrays, whose
    /// dimensions differ.
    pub(super) fn coerce_array_dispatch_receiver(&mut self, receiver: Ty, code: &mut CodeBuilder) {
        if type_descriptor(receiver).starts_with("[[") {
            let object_array = self.cw.class_ref("[Ljava/lang/Object;");
            code.checkcast(object_array);
        }
    }

    pub(super) fn emit_builtin_member(
        &mut self,
        expression: krusty::ir::ExprId,
        operation: &krusty::ir::IrIntrinsic,
        receiver: krusty::ir::ExprId,
        arguments: &[krusty::ir::ExprId],
        code: &mut CodeBuilder,
    ) {
        match operation {
            krusty::ir::IrIntrinsic::ArraySize => {
                // `size` consumes its receiver at its own dispatch slot: `[Ljava/lang/Object;` for
                // `Array<T>`, the array itself for a primitive array. A generic result reaches it
                // in its declaration's erased slot, cast only when that slot is not an array.
                // `arraylength` takes any array, so a smart cast of one array to another writes no
                // cast of its own: the receiver is read at the slot below.
                let value = self.array_operand_ty(receiver);
                let operand = self.slot_operand(receiver);
                let stack = self.emit_consumed_operand(operand, code);
                if type_descriptor(stack).starts_with('[') {
                    self.coerce_array_dispatch_receiver(stack, code);
                } else {
                    let slot = if value.non_null().is_reference_array() {
                        Ty::array(Ty::nullable(Ty::obj("kotlin/Any")))
                    } else {
                        value
                    };
                    self.coerce_reference_on_stack(stack, slot, code);
                }
                self.mark_intrinsic_instruction(expression, code);
                code.arraylength();
            }
            krusty::ir::IrIntrinsic::StringGet | krusty::ir::IrIntrinsic::StringLength => {
                self.emit_string_member(expression, operation, receiver, arguments, code)
            }
            krusty::ir::IrIntrinsic::EnumOrdinal => {
                self.emit_value(receiver, code);
                self.mark_dispatch_line(expression, code);
                // kotlinc names the receiver's checked static classifier in the Methodref. JVM
                // lookup then finds the inherited `Enum.name()` implementation. The receiver type
                // is already in its physical JVM form here; no source spelling is reconstructed.
                let owner = self
                    .value_ty(receiver)
                    .obj_internal()
                    .expect("checked Enum.ordinal receiver has a JVM classifier")
                    .render();
                let method = self.cw.methodref(&owner, "ordinal", "()I");
                code.invokevirtual(method, 0, 1);
            }
            krusty::ir::IrIntrinsic::EnumName => {
                self.emit_value(receiver, code);
                self.mark_dispatch_line(expression, code);
                // As for `ordinal`, the Methodref names the receiver's checked static classifier.
                let owner = self
                    .value_ty(receiver)
                    .obj_internal()
                    .expect("checked Enum.name receiver has a JVM classifier")
                    .render();
                let method = self.cw.methodref(&owner, "name", "()Ljava/lang/String;");
                code.invokevirtual(method, 0, 1);
            }
            krusty::ir::IrIntrinsic::NullableAnyToString { .. } => {
                self.emit_string_conversion(expression, receiver, code)
            }
            _ => unreachable!("{operation:?} is not a builtin member operation"),
        }
    }

    /// `String.get` (`charAt`) or `String.length` (`length`) on `receiver`. Both are real
    /// dispatches, so the call's line returns at the `invokevirtual`, after the receiver. An
    /// inlined receiver forgets the line in effect, and this mark is what puts it on `length`.
    fn emit_string_member(
        &mut self,
        expression: krusty::ir::ExprId,
        operation: &krusty::ir::IrIntrinsic,
        receiver: krusty::ir::ExprId,
        arguments: &[krusty::ir::ExprId],
        code: &mut CodeBuilder,
    ) {
        self.emit_value(receiver, code);
        match operation {
            krusty::ir::IrIntrinsic::StringGet => {
                self.emit_value(arguments[0], code);
                self.mark_dispatch_line(expression, code);
                let method = self.cw.methodref("java/lang/String", "charAt", "(I)C");
                code.invokevirtual(method, 1, 1);
            }
            krusty::ir::IrIntrinsic::StringLength => {
                self.mark_dispatch_line(expression, code);
                let method = self.cw.methodref("java/lang/String", "length", "()I");
                code.invokevirtual(method, 0, 1);
            }
            _ => unreachable!("{operation:?} is not a String member"),
        }
    }

    /// The value a platform scalar `operand` (`Int!`) is converted from, when the operand only
    /// restates that type.
    fn platform_scalar_producer(&self, operand: krusty::ir::ExprId) -> Option<krusty::ir::ExprId> {
        let platform_scalar = |expression| {
            self.ir.logical_type(expression).is_some_and(|ty| {
                ty.is_platform_nullable() && ty.platform_lower_bound().is_jvm_scalar()
            })
        };
        let krusty::ir::IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = *self.ir.expr(operand)
        else {
            return None;
        };
        (platform_scalar(operand) && platform_scalar(arg)).then_some(arg)
    }

    /// A value's string conversion (`Any?.toString()`, or `toString()` on a primitive): kotlinc's
    /// one-argument string concatenation, `String.valueOf` overloaded by the value's JVM type (a
    /// `Byte`/`Short` widened to `int`). A non-null type parameter with a signed primitive upper
    /// bound (`T : Int`, `T & Any`) is not a concrete primitive in `FlattenStringConcatenationLowering`,
    /// so it dispatches `<Wrapper>.toString()` instead. The call marks its own line, as kotlinc's
    /// `visitCall` does.
    fn emit_string_conversion(
        &mut self,
        expression: krusty::ir::ExprId,
        receiver: krusty::ir::ExprId,
        code: &mut CodeBuilder,
    ) {
        let semantic = self.value_ty(receiver);
        let virtual_to_string_owner = if semantic == Ty::Unit {
            // A Unit expression leaves no value. Materialize its semantic singleton through the
            // ordinary reference-consumer adapter, then dispatch the selected `toString` exactly
            // as kotlinc does.
            let unit = Ty::obj("kotlin/Unit");
            self.emit_value_as(receiver, unit, code);
            Some("kotlin/Unit")
        } else if let Some(wrapper) = self.primitive_type_parameter_wrapper(receiver, semantic) {
            if let Some(boxed) = self.smart_cast_box(receiver) {
                let source = self.emit_consumed_operand(boxed, code);
                self.coerce_reference_on_stack(source, Ty::nullable(semantic), code);
            } else {
                self.emit_value(receiver, code);
                self.box_scalar_operand(semantic, code);
            }
            Some(wrapper)
        } else {
            None
        };
        if let Some(owner) = virtual_to_string_owner {
            self.mark_dispatch_line(expression, code);
            let method = self.cw.methodref(owner, "toString", "()Ljava/lang/String;");
            code.invokevirtual(method, 0, 1);
            return;
        }
        let wrapper = primitive_bounded_type_param_wrapper(self.ir.logical_type(receiver));
        if let Some(wrapper) = wrapper {
            let wrapper_ty = Ty::obj(wrapper);
            if let Some(operand) = self.consumed_implicit_cast_operand(receiver) {
                let stack = self.emit_consumed_operand(operand, code);
                if stack.is_jvm_scalar() {
                    box_prim_free(self.cw, code, stack);
                } else {
                    self.coerce_reference_on_stack(stack, wrapper_ty, code);
                }
            } else if semantic.is_jvm_scalar() {
                self.emit_value(receiver, code);
                box_prim_free(self.cw, code, semantic);
            } else {
                self.emit_value_as(receiver, wrapper_ty, code);
            }
        } else if let Some(produced) = self.platform_scalar_producer(receiver) {
            // A platform `Int!` is consumed as an `Object` by `valueOf`, so an erased result
            // reaches it without a cast.
            self.emit_consumed_operand(produced, code);
        } else if semantic.is_reference() {
            // `String.valueOf(Object)` takes the value as the `Object` a generic call's erased
            // result already is, so no cast to the result's own type comes first.
            self.emit_consumed_operand(receiver, code);
        } else {
            self.emit_value(receiver, code);
        }
        self.mark_dispatch_line(expression, code);
        if let Some(wrapper) = wrapper {
            let method = self
                .cw
                .methodref(wrapper, "toString", "()Ljava/lang/String;");
            code.invokevirtual(method, 0, 1);
            return;
        }
        let descriptor = match semantic {
            Ty::Int | Ty::Short | Ty::Byte => "(I)Ljava/lang/String;",
            Ty::Long => "(J)Ljava/lang/String;",
            Ty::Boolean => "(Z)Ljava/lang/String;",
            Ty::Char => "(C)Ljava/lang/String;",
            Ty::Double => "(D)Ljava/lang/String;",
            Ty::Float => "(F)Ljava/lang/String;",
            _ => "(Ljava/lang/Object;)Ljava/lang/String;",
        };
        let method = self.cw.methodref("java/lang/String", "valueOf", descriptor);
        code.invokestatic(method, slot_words(semantic) as i32, 1);
    }

    /// JVM wrapper internal name when `receiver` holds a non-null type parameter bounded by a JVM
    /// scalar (`T : Int`), whose explicit `toString()` dispatches virtually on the boxed wrapper
    /// rather than through `String.valueOf(primitive)`.
    fn primitive_type_parameter_wrapper(
        &self,
        receiver: krusty::ir::ExprId,
        semantic: Ty,
    ) -> Option<&'static str> {
        if !semantic.is_jvm_scalar() {
            return None;
        }
        let mut current = receiver;
        loop {
            if let Some(logical) = self.ir.logical_type(current) {
                if matches!(
                    logical.kind(),
                    krusty::types::TyKind::TyParam(..) | krusty::types::TyKind::Var(..)
                ) && !logical.is_nullable()
                    && ir_ty_to_jvm(&logical) == semantic
                {
                    return super::scalar_coercion::scalar_box_owner(semantic);
                }
            }
            if let krusty::ir::IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } = self.ir.expr(current)
            {
                current = *arg;
            } else {
                break;
            }
        }
        None
    }
}

/// The JVM wrapper class owning virtual `toString()` when `logical` is a non-null type parameter
/// whose resolved upper bound is a signed JVM primitive.
fn primitive_bounded_type_param_wrapper(logical: Option<Ty>) -> Option<&'static str> {
    let mut ty = logical?;
    let mut saw_ty_param = false;
    let mut non_null_override = false;
    loop {
        match ty.kind() {
            krusty::types::TyKind::TyParam(_, bound) => {
                saw_ty_param = true;
                ty = bound;
            }
            krusty::types::TyKind::DefinitelyNotNull(inner) => {
                non_null_override = true;
                ty = inner;
            }
            krusty::types::TyKind::Nullable(inner) if non_null_override => {
                ty = inner;
            }
            _ => break,
        }
    }
    if !saw_ty_param {
        return None;
    }
    Some(match ty {
        Ty::Int => "java/lang/Integer",
        Ty::Long => "java/lang/Long",
        Ty::Short => "java/lang/Short",
        Ty::Byte => "java/lang/Byte",
        Ty::Boolean => "java/lang/Boolean",
        Ty::Char => "java/lang/Character",
        Ty::Float => "java/lang/Float",
        Ty::Double => "java/lang/Double",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::primitive_bounded_type_param_wrapper;
    use krusty::types::{Ty, TyKind};

    fn ty_param(name: &str, bound: Ty) -> Ty {
        Ty::ty_param(name, bound)
    }

    #[test]
    fn maps_signed_primitive_bounded_type_parameters_to_wrapper_classes() {
        for (bound, wrapper) in [
            (Ty::Int, "java/lang/Integer"),
            (Ty::Long, "java/lang/Long"),
            (Ty::Short, "java/lang/Short"),
            (Ty::Byte, "java/lang/Byte"),
            (Ty::Boolean, "java/lang/Boolean"),
            (Ty::Char, "java/lang/Character"),
            (Ty::Float, "java/lang/Float"),
            (Ty::Double, "java/lang/Double"),
        ] {
            let param = ty_param("T", bound);
            assert_eq!(
                primitive_bounded_type_param_wrapper(Some(param)),
                Some(wrapper)
            );
        }

        let chained = ty_param("U", ty_param("T", Ty::Int));
        assert_eq!(
            primitive_bounded_type_param_wrapper(Some(chained)),
            Some("java/lang/Integer")
        );

        let dnn = Ty::from(TyKind::DefinitelyNotNull(ty_param(
            "T",
            Ty::nullable(Ty::Int),
        )));
        assert_eq!(
            primitive_bounded_type_param_wrapper(Some(dnn)),
            Some("java/lang/Integer")
        );
    }

    #[test]
    fn skips_concrete_primitives_nullable_type_params_and_non_signed_bounds() {
        assert_eq!(primitive_bounded_type_param_wrapper(None), None);
        assert_eq!(primitive_bounded_type_param_wrapper(Some(Ty::Int)), None);
        assert_eq!(
            primitive_bounded_type_param_wrapper(Some(ty_param("T", Ty::nullable(Ty::Int)))),
            None
        );
        assert_eq!(
            primitive_bounded_type_param_wrapper(Some(Ty::nullable(ty_param("T", Ty::Int)))),
            None
        );
        assert_eq!(
            primitive_bounded_type_param_wrapper(Some(ty_param("T", Ty::UInt))),
            None
        );
        assert_eq!(
            primitive_bounded_type_param_wrapper(Some(ty_param("T", Ty::obj("kotlin/Any")))),
            None
        );
    }
}
