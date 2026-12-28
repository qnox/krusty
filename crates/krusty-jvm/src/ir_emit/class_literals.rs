//! Kotlin class literals: the `java.lang.Class` token kotlinc's `generateClassLiteralReference`
//! loads, wrapped into a `KClass`.

use super::{ir_ty_to_jvm, Ty};
use krusty::ir::{ExprId, IrExpr, IrTypeOp};
use krusty::jvm::classfile::CodeBuilder;
use krusty::types::TypeName;

impl super::Emitter<'_> {
    /// `X::class` or `value::class`: the class token wrapped into a `KClass`.
    pub(super) fn emit_kclass_literal(
        &mut self,
        classifier: Option<Ty>,
        value: Option<ExprId>,
        type_argument: bool,
        code: &mut CodeBuilder,
    ) {
        if !self.emit_java_class_token(classifier, value, type_argument, false, code) {
            return;
        }
        let reflection = self.cw.methodref(
            "kotlin/jvm/internal/Reflection",
            "getOrCreateKotlinClass",
            "(Ljava/lang/Class;)Lkotlin/reflect/KClass;",
        );
        code.invokestatic(reflection, 1, 1);
    }

    /// Whether `operand` is a Kotlin class literal, including a reified `T::class` placeholder in an
    /// emitted inline body: kotlinc's `isClassValue` operands of a class-token comparison.
    pub(super) fn is_class_value(&self, operand: ExprId) -> bool {
        matches!(
            self.ir.expr(operand),
            IrExpr::KClassLiteral { .. } | IrExpr::ReifiedClassMarker { kclass: true, .. }
        )
    }

    /// The `java.lang.Class` token of a class value operand (see [`Self::is_class_value`]), with
    /// a primitive loading its wrapper class as kotlinc's `Equals` does for `if_acmp*`.
    pub(super) fn emit_class_value_token(&mut self, operand: ExprId, code: &mut CodeBuilder) {
        match self.ir.expr(operand).clone() {
            IrExpr::KClassLiteral {
                classifier,
                value,
                type_argument,
            } => {
                self.emit_java_class_token(classifier, value, type_argument, true, code);
            }
            IrExpr::ReifiedClassMarker { name, erased, .. } => {
                self.emit_reified_class_token(&name, erased, code);
            }
            _ => self
                .run
                .set_emit_error("class-token comparison over a non-class operand".to_string()),
        }
    }

    /// kotlinc's reified class placeholder: `reifiedOperationMarker(4, "T")` then the erased
    /// class constant, a pair a splicer patches with the call-site class.
    pub(super) fn emit_reified_class_token(
        &mut self,
        name: &str,
        erased: TypeName,
        code: &mut CodeBuilder,
    ) {
        code.push_int(4, self.cw);
        code.push_string(name, self.cw);
        let marker = self.cw.methodref(
            "kotlin/jvm/internal/Intrinsics",
            "reifiedOperationMarker",
            "(ILjava/lang/String;)V",
        );
        code.invokestatic(marker, 2, 0);
        code.ldc_class(&erased.render(), self.cw);
    }

    /// A reified `T::class.java`: the marker and class constant, cast to the `Class` they stand for.
    pub(super) fn emit_reified_java_class(
        &mut self,
        name: &str,
        erased: TypeName,
        code: &mut CodeBuilder,
    ) {
        self.emit_reified_class_token(name, erased, code);
        let class = self.cw.class_ref("java/lang/Class");
        code.checkcast(class);
    }

    /// The `java.lang.Class` token of a class literal, kotlinc's `generateClassLiteralReference`
    /// before `wrapIntoKClass`. A primitive names its own class (`Integer.TYPE`) unless
    /// `wrap_primitives` asks for the wrapper's; a type parameter, even one an inlined call
    /// substituted by a primitive, and any other classifier load their boxed class constant. A bound
    /// literal asks its value's runtime class, except that a primitive value is discarded and its
    /// static class loaded instead (`JavaClassProperty.invokeWith`). Returns `false` after
    /// recording an emit error for a malformed literal.
    pub(super) fn emit_java_class_token(
        &mut self,
        classifier: Option<Ty>,
        value: Option<ExprId>,
        type_argument: bool,
        wrap_primitives: bool,
        code: &mut CodeBuilder,
    ) -> bool {
        match (classifier, value) {
            (Some(classifier), None) => match primitive_wrapper(classifier) {
                Some(wrapper) if !type_argument => {
                    self.primitive_class(wrapper, wrap_primitives, code)
                }
                _ => {
                    // `Unit::class` is the `kotlin.Unit` object's class, never the `void` return.
                    let classifier = krusty::types::stored_value_ty(classifier);
                    let descriptor = super::boxed_descriptor(classifier);
                    let internal = descriptor
                        .strip_prefix('L')
                        .and_then(|descriptor| descriptor.strip_suffix(';'))
                        .unwrap_or(&descriptor);
                    code.ldc_class(internal, self.cw);
                }
            },
            (None, Some(value)) => {
                let operand = self.class_literal_operand(value);
                // kotlinc asks the value as it reaches a reference consumer: a box that a generic
                // call or a reference array left is asked for its class at run time, and only a
                // primitive on the stack names its own, whatever its checked type is called.
                let boxed_by_declaration = self.is_boxed_in_kotlinc(operand);
                let object = Ty::obj("java/lang/Object");
                let held = self.emit_slot_operand(operand, object, code);
                let mut held = ir_ty_to_jvm(&held);
                // A `Unit` call leaves nothing, and its value is the `kotlin.Unit` object.
                if self.materialize_unit(held, ir_ty_to_jvm(&object), code) {
                    held = ir_ty_to_jvm(&object);
                }
                let ty = self.bound_class_literal_ty(operand, held);
                let primitive = held.is_jvm_scalar() && !boxed_by_declaration;
                match primitive_wrapper(ty).filter(|_| primitive) {
                    Some(wrapper) => {
                        if matches!(held, Ty::Long | Ty::Double) {
                            code.pop2();
                        } else {
                            code.pop();
                        }
                        self.primitive_class(wrapper, wrap_primitives, code);
                    }
                    None => {
                        self.box_scalar_operand(ty, code);
                        let get_class = self.cw.methodref(
                            "java/lang/Object",
                            "getClass",
                            "()Ljava/lang/Class;",
                        );
                        code.invokevirtual(get_class, 0, 1);
                    }
                }
            }
            _ => {
                self.run.set_emit_error(
                    "checked class literal has an invalid operand shape".to_string(),
                );
                return false;
            }
        }
        true
    }

    /// A primitive's class, which its wrapper holds in the static `TYPE`, or with
    /// `wrap_primitives` the wrapper class itself.
    fn primitive_class(&mut self, wrapper: &str, wrap_primitives: bool, code: &mut CodeBuilder) {
        if wrap_primitives {
            code.ldc_class(wrapper, self.cw);
        } else {
            let field = self.cw.fieldref(wrapper, "TYPE", "Ljava/lang/Class;");
            code.getstatic(field, 1);
        }
    }
}

impl super::Emitter<'_> {
    /// The expression whose class a bound literal over `value` names: the coercions around it only
    /// change how the value is held, so a boxed primitive is still that primitive and a reference a
    /// smart cast views as a primitive is still a reference. A coercion that converts a primitive
    /// into another type is a different value, and one over a result that arrives erased is what
    /// leaves the box in its slot.
    fn class_literal_operand(&self, mut value: ExprId) -> ExprId {
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(value)
        {
            if self.converts_primitive(*arg, *type_operand)
                || self.erased_reference_result(value).is_some()
            {
                break;
            }
            value = *arg;
        }
        value
    }

    /// Whether viewing `value` as `target` changes which primitive it is, as `Int.toLong`, a
    /// `Char`'s `code` or `toUInt` do.
    fn converts_primitive(&self, value: ExprId, target: Ty) -> bool {
        let held = self.value_ty(value);
        if !ir_ty_to_jvm(&held).is_jvm_scalar() || !ir_ty_to_jvm(&target).is_jvm_scalar() {
            return false;
        }
        let source = self.ir.logical_type(value).unwrap_or(held);
        !source.non_null().is_ty_param() && source.non_null() != target.non_null()
    }

    /// Whether kotlinc holds `value` by reference although this backend may already have unboxed
    /// it: the result of a declaration that returns a type parameter erasing to a reference, also
    /// when the call was inlined, or of an explicit cast, which checks for the box.
    fn is_boxed_in_kotlinc(&self, value: ExprId) -> bool {
        // A dependency expansion records its declared result on the expression that replaced
        // the call.
        let generic_result = self
            .ir
            .call_declared_ret
            .get(&value)
            .copied()
            .or_else(|| self.ir.declared_call_result(value))
            .is_some_and(|declared| {
                declared.non_null().is_ty_param() && ir_ty_to_jvm(&declared).is_reference()
            });
        generic_result
            || matches!(
                self.ir.expr(value),
                IrExpr::TypeOp {
                    op: IrTypeOp::Cast | IrTypeOp::CastNonNull,
                    ..
                }
            )
    }

    /// The type whose runtime class a bound class literal names. A scalar value sits in its JVM
    /// carrier (an unsigned value in the signed one), so the checked scalar type, not the slot,
    /// decides the box: `u::class` for a `UInt` is `kotlin.UInt`, never `int`. A type parameter
    /// names no class of its own, so a primitive bound's carrier is what the value is.
    fn bound_class_literal_ty(&self, value: ExprId, physical: Ty) -> Ty {
        self.ir
            .logical_type(value)
            .filter(|checked| {
                !checked.non_null().is_ty_param() && checked.scalar_value_repr() == Some(physical)
            })
            .unwrap_or(physical)
    }
}

/// The wrapper class of a JVM primitive type; `None` for a reference or an unsigned value class.
fn primitive_wrapper(ty: Ty) -> Option<&'static str> {
    (ty.scalar_value_repr() == Some(ty))
        .then(|| krusty::jvm::jvm_class_map::wrapper_internal(ty))
        .flatten()
}
