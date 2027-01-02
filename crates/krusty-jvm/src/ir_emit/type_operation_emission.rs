//! JVM realization of common-IR type operations.
//!
//! Checked common IR fixes the semantic operation and target. This boundary owns wrapper classes,
//! erasure, null-check call shape, reload-versus-dup selection, casts, and numeric representation.

use krusty::ir::TypeCheckRole;
use krusty::ir::{ExprId, IrBindingStability, IrExpr, IrTypeOp};
use krusty::jvm::classfile::CodeBuilder;
use krusty::jvm::type_intrinsics::{
    cast, function_arity_check, instance_check, CastCheck, InstanceCheck, IntrinsicCall,
    SUSPEND_FUNCTION_MARKER,
};
use krusty::kotlin_version::Quirk;
use krusty::types::{stored_value_ty, Ty};

use super::method_defaults::is_value_class_box_result;
use super::scalar_coercion::{is_signed_number, numeric_unbox_source, unbox_number_then_convert};
use super::{
    box_prim_free, emit_num_conv, implicit_reference_coercion, ir_ty_to_jvm, load,
    semantic_scalar_adapter, unbox_prim_from, unbox_prim_from_descriptor, Emitter, TempRole,
};

/// How a non-null cast (`as T`) checks its operand for null before its `checkcast`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NonNullCastCheck {
    /// A scalar or a value proven non-null: no check.
    Unchecked,
    /// The operand is a stable local, which the check and the cast each load.
    Reread,
    /// Any other operand: kotlinc's type-operator lowering binds it to a temporary (`irLetS`) that
    /// the check and the cast both read, which its optimizer later folds into a `dup`. The store
    /// exists while kotlinc decides whether an `@InlineOnly` call's argument can move in place.
    Temporary,
}

/// One type operation being emitted: the IR node, its operator and operand, the checked target
/// type, that type's JVM erasure and the class name a check or cast names.
#[derive(Clone, Copy)]
struct TypeOperation<'a> {
    expression: ExprId,
    op: IrTypeOp,
    arg: ExprId,
    type_operand: Ty,
    jvm_ty: Ty,
    internal: &'a str,
    unbox_scalar: bool,
}
impl Emitter<'_> {
    /// The operand of a reified type operation and the marker a later expansion rewrites. The
    /// marker and the operation take a reference: a scalar operand is boxed first, as kotlinc's
    /// `-value as T` boxes the negated `Double`.
    pub(super) fn emit_reified_operation_marker(
        &mut self,
        arg: ExprId,
        mode: i32,
        name: &str,
        code: &mut CodeBuilder,
    ) {
        self.emit_value(arg, code);
        let physical = self.value_ty(arg);
        if physical.is_jvm_scalar() {
            let semantic = self.ir.logical_type(arg).unwrap_or(physical);
            super::box_prim_free(
                self.cw,
                code,
                super::semantic_scalar_adapter(semantic, physical),
            );
        }
        code.push_int(mode, self.cw);
        code.push_string(name, self.cw);
        let marker = self.cw.methodref(
            "kotlin/jvm/internal/Intrinsics",
            "reifiedOperationMarker",
            "(ILjava/lang/String;)V",
        );
        code.invokestatic(marker, 2, 0);
    }

    pub(super) fn emit_type_operation(
        &mut self,
        expression: ExprId,
        op: IrTypeOp,
        arg: ExprId,
        type_operand: Ty,
        code: &mut CodeBuilder,
    ) {
        // A primitive target of `instanceof`/`checkcast` (`x is Int`) tests the boxed wrapper.
        // A primitive-array value class records whether this operation names the box or the
        // carrier; those two classes share one descriptor, so the record decides.
        let jvm_ty = ir_ty_to_jvm(&type_operand);
        let internal = self.type_operation_class_name(expression, type_operand);
        krusty::trace_compiler!(
            "value_classes",
            "emit type op={op:?} arg={arg} {:?} arg_ty={:?} operand={type_operand:?} jvm={jvm_ty:?} internal={internal}",
            self.ir.expr(arg),
            self.value_ty(arg),
        );
        if let IrExpr::Block { stmts, value } = self.ir.expr(arg) {
            krusty::trace_compiler!(
                "value_classes",
                "type op block arg={arg} stmts={:?} value={:?}",
                stmts
                    .iter()
                    .map(|&expression| (expression, self.ir.expr(expression)))
                    .collect::<Vec<_>>(),
                value.map(|expression| (expression, self.ir.expr(expression))),
            );
        }
        if op == IrTypeOp::ImplicitCoercion && self.inline_coercions.is_deferred(expression) {
            let physical = if self.emit_erased_suspension_result(arg, jvm_ty, code) {
                Ty::obj("java/lang/Object")
            } else {
                self.emit_implicit_coercion_operand(arg, type_operand, code)
                    .0
            };
            self.inline_coercions
                .record_deferred_result(expression, physical);
            return;
        }
        let coercion_owner = (op == IrTypeOp::ImplicitCoercion)
            .then(|| self.inline_result_coercion_owner(arg, code.stack_height()))
            .flatten();
        let enclosing = self.inline_coercions.replace_pending(coercion_owner);
        self.emit_type_operation_now(
            TypeOperation {
                expression,
                op,
                arg,
                type_operand,
                jvm_ty,
                internal: &internal,
                unbox_scalar: true,
            },
            code,
        );
        if coercion_owner.is_some()
            && !self.finish_pending_inline_stack_coercion(code)
            && !code.is_dead()
        {
            self.run.set_emit_error(
                "an inline-result coercion did not reach its spliced lambda block".to_string(),
            );
        }
        self.inline_coercions.restore_pending(enclosing);
    }

    /// kotlinc unboxes an erased `Byte` or `Short` read that is widened to `Int`, `Long`, `Float`
    /// or `Double` straight into the wider type (`Number.intValue`, `Number.longValue`), never
    /// narrowing to the sub-int type first. `arg` reaches such a read through implicit
    /// coercions to `Byte` or `Short` over a call that leaves an erased reference.
    fn emit_widened_erased_sub_int_read(
        &mut self,
        arg: ExprId,
        widened: Ty,
        code: &mut CodeBuilder,
    ) -> bool {
        if !matches!(widened, Ty::Int | Ty::Long | Ty::Float | Ty::Double) {
            return false;
        }
        let mut read = arg;
        let mut sub_int = false;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: inner,
            type_operand,
            ..
        } = self.ir.expr(read)
        {
            if !matches!(*type_operand, Ty::Byte | Ty::Short) {
                return false;
            }
            sub_int = true;
            read = *inner;
        }
        if !sub_int
            || !matches!(
                self.ir.expr(read),
                IrExpr::Call { .. } | IrExpr::MethodCall { .. }
            )
            || !self.value_ty(read).is_reference()
        {
            return false;
        }
        let produced = self.emit_consumed_operand(read, code);
        unbox_prim_from(self.cw, code, produced, widened);
        true
    }

    fn emit_type_operation_now(&mut self, operation: TypeOperation<'_>, code: &mut CodeBuilder) {
        let TypeOperation {
            expression,
            op,
            arg,
            type_operand,
            jvm_ty,
            internal,
            unbox_scalar: _,
        } = operation;
        if op == IrTypeOp::ImplicitCoercion && self.erased_results.contains(&expression) {
            if matches!(
                self.erased_reference_result(expression),
                Some(super::operand_representation::ErasedResult::Coerced { .. })
            ) {
                self.emit_consumed_operand(expression, code);
                return;
            }
            if self.emit_erased_suspension_result(arg, Ty::obj("java/lang/Object"), code) {
                return;
            }
        }
        if op == IrTypeOp::ImplicitCoercion && self.emit_erased_suspension_result(arg, jvm_ty, code)
        {
            return;
        }
        if op == IrTypeOp::ImplicitCoercion
            && self.emit_widened_erased_sub_int_read(arg, type_operand, code)
        {
            return;
        }
        // A conditional's value that the flow proved to be its branches' common bound
        // (`val n: Number = if (c) 1 else 2L`) is converted where each branch produces it, as an
        // implicit coercion is. A written `as` is not.
        let flow_cast = op == IrTypeOp::Cast
            && !self.ir.written_casts.contains(&expression)
            && matches!(
                self.ir.expr(expression),
                IrExpr::TypeOp {
                    flow_proven: true,
                    ..
                }
            );
        let distributed_to = (op == IrTypeOp::ImplicitCoercion || flow_cast)
            .then(|| {
                let target = ir_ty_to_jvm(&stored_value_ty(type_operand));
                if flow_cast {
                    self.flow_cast_distributing_to(arg, target)
                } else {
                    self.conditional_distributing_to(arg, target)
                }
                .map(|conditional| (conditional, target))
            })
            .flatten();
        if let Some((conditional, target)) = distributed_to {
            self.branch_casts.insert(conditional, target);
        }
        let (physical_arg, semantic_arg) = match op {
            IrTypeOp::ImplicitCoercion => {
                self.emit_implicit_coercion_operand(arg, type_operand, code)
            }
            IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf => {
                let arg = self.instance_check_operand(arg);
                self.emit_type_op_operand(arg, code)
            }
            _ => {
                // kotlinc declares the null-check temporary of a non-null cast before it
                // evaluates the operand, so the operand's own locals sit above that slot.
                let reserved = (op == IrTypeOp::CastNonNull
                    && !self.casts_reference_array_without_check(arg, type_operand)
                    && self.non_null_cast_check(expression, arg, self.value_ty(arg))
                        == NonNullCastCheck::Temporary)
                    .then(|| {
                        self.frame
                            .enter_temp(TempRole::PlatformValueCheck, Ty::obj("A"))
                    });
                let operand = if self.ir.written_casts.contains(&expression) {
                    self.marking_boxed_operand(arg, |emitter| emitter.emit_cast_operand(arg, code))
                } else {
                    self.emit_cast_operand(arg, code)
                };
                if let Some(reserved) = reserved {
                    self.frame.leave_temp(reserved);
                }
                operand
            }
        };
        if op == IrTypeOp::ImplicitCoercion {
            self.mark_intrinsic_instruction(expression, code);
            // In a generated invocation, loading a captured primitive has no call-site position.
            // The first instruction owned by its argument is the boxing for the erased slot.
            if self.ir.jvm_storage_coercions.contains(&arg)
                && physical_arg.is_jvm_scalar()
                && ir_ty_to_jvm(&stored_value_ty(type_operand)).is_reference()
            {
                self.mark_dispatch_line(expression, code);
            }
        }
        // kotlinc rewrites a written upcast of a value class around its box: a value carried
        // unboxed is boxed in place and cast no further, and an already boxed (nullable) operand
        // is never null-checked and, as `Any`, never cast either.
        let unsigned_upcast =
            self.is_written_unsigned_upcast(expression, semantic_arg, type_operand);
        if unsigned_upcast && (physical_arg.is_jvm_scalar() || internal == "java/lang/Object") {
            if physical_arg.is_jvm_scalar() {
                box_prim_free(
                    self.cw,
                    code,
                    semantic_scalar_adapter(semantic_arg, physical_arg),
                );
            }
            return;
        }
        let op = if unsigned_upcast { IrTypeOp::Cast } else { op };
        if matches!(op, IrTypeOp::Cast | IrTypeOp::CastNonNull)
            && self.is_compatible_reference_array_cast(semantic_arg, type_operand)
        {
            self.emit_implicit_coercion(arg, type_operand, physical_arg, code);
            return;
        }
        // kotlinc lowers a non-null cast (`TypeOperatorLowering`) with a temporary variable and
        // check ahead of its conversion, marking the evaluated operand's line before boxing and the
        // cast's own line at the check; a nullable `as T?` stays unlowered and marks neither.
        if op == IrTypeOp::CastNonNull && self.ir.written_casts.contains(&expression) {
            self.mark_initializer_start(arg, code);
        }
        match op {
            IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf if type_operand.is_nullable() => {
                if physical_arg.is_jvm_scalar() {
                    box_prim_free(
                        self.cw,
                        code,
                        semantic_scalar_adapter(semantic_arg, physical_arg),
                    );
                }
                self.emit_nullable_instance_check(internal, type_operand, code);
                if op == IrTypeOp::NotInstanceOf {
                    self.emit_negated_instance_result(code);
                }
            }
            IrTypeOp::InstanceOf => {
                if physical_arg.is_jvm_scalar() {
                    box_prim_free(
                        self.cw,
                        code,
                        semantic_scalar_adapter(semantic_arg, physical_arg),
                    );
                }
                self.emit_instance_check(internal, type_operand, code);
            }
            IrTypeOp::NotInstanceOf => {
                if physical_arg.is_jvm_scalar() {
                    box_prim_free(
                        self.cw,
                        code,
                        semantic_scalar_adapter(semantic_arg, physical_arg),
                    );
                }
                self.emit_instance_check(internal, type_operand, code);
                self.emit_negated_instance_result(code);
            }
            IrTypeOp::Cast
                if distributed_to.is_some_and(|(conditional, _)| {
                    self.branch_casts.remove(&conditional).is_none()
                }) => {}
            IrTypeOp::Cast => {
                // kotlinc writes a `checkcast` for every cast and then deletes the ones whose
                // operand already has exactly the target's JVM type (an erasure-narrowing tag
                // where the value is already that type, `List<T>` read tagged `List<Int>`). A cast
                // to `java/lang/Object` from anything narrower stays.
                if physical_arg.is_jvm_scalar() {
                    box_prim_free(
                        self.cw,
                        code,
                        semantic_scalar_adapter(semantic_arg, physical_arg),
                    );
                }
                // Only a written `as` asks `TypeIntrinsics`; a compiler-inserted narrowing (an
                // `as?` after its `is`) is kotlinc's implicit cast, a plain `checkcast`.
                if let Some(intrinsic) = self.written_cast_intrinsic(expression, type_operand) {
                    self.emit_intrinsic_cast(internal, intrinsic, code);
                    return;
                }
                // For a written `as` cast, always emit `checkcast` and let `RedundantCheckCast`
                // (`jvm::bytecode_passes::redundant_checkcasts`) remove genuinely redundant casts —
                // keeping casts on `this` (`"fake"` owner), casts in methods with a reified marker,
                // and casts to `java/lang/Object` from narrower types, matching kotlinc. Compiler-
                // inserted narrowings (`!written_casts.contains(&expression)`, e.g. `as?` after
                // `is` or smart casts) skip `checkcast` when the operand already has the target
                // class or when the target is `java/lang/Object` (except an inlined type-parameter
                // local whose slot may hold a boxed scalar).
                let redundant = if self.reads_continuation_in_lambda(arg, physical_arg, internal) {
                    // kotlinc's lambda method passes the fake continuation, which the state machine
                    // replaces with a bare `aload_0`: no cast to the interface it already is.
                    true
                } else if self.ir.written_casts.contains(&expression)
                    || (internal == "java/lang/Object"
                        && semantic_arg.non_null().is_ty_param()
                        && matches!(self.ir.expr(self.slot_operand(arg)), IrExpr::GetValue(_)))
                {
                    false
                } else if internal == "java/lang/Object" || physical_arg == Ty::Null {
                    true
                } else if physical_arg.is_jvm_scalar() {
                    semantic_arg.non_null().boxed_ref().is_some_and(|source| {
                        krusty::jvm::names::instanceof_internal_name(source) == internal
                    })
                } else {
                    // Compare the cast target that was actually chosen. A primitive-array value
                    // class's carrier and box share a descriptor, so descriptor equality with the
                    // JVM type would skip the checkcast that names the box.
                    krusty::jvm::names::instanceof_internal_name(physical_arg) == internal
                };
                if !redundant {
                    let class = self.cast_class_ref(expression, internal);
                    code.checkcast(class);
                }
            }
            IrTypeOp::CastNonNull => {
                self.emit_non_null_cast(operation, physical_arg, semantic_arg, code);
            }
            IrTypeOp::ImplicitCoercion => {
                // A conditional's branches applied the conversion when they produced the value.
                if distributed_to
                    .is_none_or(|(conditional, _)| self.branch_casts.remove(&conditional).is_some())
                {
                    if let Some((target_expr, line_owner, line)) = self.operand_lines.pre_unbox_line
                    {
                        if target_expr == expression
                            && physical_arg.is_reference()
                            && ir_ty_to_jvm(&stored_value_ty(type_operand)).is_jvm_scalar()
                        {
                            self.operand_lines.pre_unbox_line = None;
                            self.mark_expression_line(line_owner, line, code);
                        }
                    }
                    self.emit_implicit_coercion(arg, type_operand, physical_arg, code);
                }
            }
            IrTypeOp::SafeCast => {}
        }
    }

    /// Whether `arg` is the machine itself (`this`) read by a lambda body placed in it and cast
    /// to an interface its class already implements: kotlinc's lambda method passes the fake
    /// continuation, which the state machine replaces with a bare `aload_0`.
    fn reads_continuation_in_lambda(&self, arg: ExprId, physical_arg: Ty, internal: &str) -> bool {
        if !(self.transformer_owns_method()
            && matches!(self.ir.expr(arg), IrExpr::GetValue(0))
            && self.continuation_is_lambda_value())
        {
            return false;
        }
        let krusty::types::TyKind::Obj(class, _) = physical_arg.non_null().kind() else {
            return false;
        };
        crate::member_dispatch::inherits(
            self.dispatch_classifiers.as_ref(),
            class,
            krusty::types::type_name(internal),
        )
        .unwrap_or(false)
    }

    /// Classfile name of an `instanceof` or `checkcast` for this type operation.
    ///
    /// Value position and a fused condition share this. A primitive-array value class's box and
    /// carrier have one descriptor, so the recorded role is what distinguishes `kotlin/UIntArray`
    /// from `[I`.
    pub(super) fn type_operation_class_name(&self, expression: ExprId, type_operand: Ty) -> String {
        if let Some(TypeCheckRole::SuspendFunctionOfArity(arity)) =
            self.ir.type_check_role(type_operand)
        {
            // `SuspendFunctionN` is not a class. kotlinc's cast names `Function{N+1}`.
            return krusty::jvm::names::function_interface_internal_name(usize::from(arity) + 1);
        }
        let jvm_ty = ir_ty_to_jvm(&type_operand);
        self.ir
            .value_class_type_operations
            .get(&expression)
            .map(|operation| crate::value_classes::type_operation_internal_name(*operation))
            .unwrap_or_else(|| {
                if jvm_ty.is_jvm_scalar() {
                    semantic_scalar_adapter(type_operand, jvm_ty)
                        .boxed_ref()
                        .map(krusty::jvm::names::instanceof_internal_name)
                        .unwrap_or_else(|| krusty::jvm::names::instanceof_internal_name(jvm_ty))
                } else {
                    krusty::jvm::names::instanceof_internal_name(jvm_ty)
                }
            })
    }

    /// `is T?` for a type the checker could not expand into `x == null || x is T`: a reified type
    /// argument substituted with a nullable type. kotlinc's `generateIsCheck` accepts `null`
    /// before the `instanceof` itself.
    pub(super) fn emit_nullable_instance_check(
        &mut self,
        internal: &str,
        type_operand: Ty,
        code: &mut CodeBuilder,
    ) {
        let other_arm = code.new_label();
        let end = code.new_label();
        code.dup();
        if !self
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::NullableInstanceOfTestsNonNullFirst)
        {
            code.ifnonnull(other_arm);
            code.pop();
            code.push_int(1, self.cw);
            code.goto(end);
            code.bind(other_arm);
            self.emit_instance_check(internal, type_operand, code);
            code.bind(end);
            return;
        }
        code.ifnull(other_arm);
        self.emit_instance_check(internal, type_operand, code);
        code.goto(end);
        code.bind(other_arm);
        code.pop();
        code.push_int(1, self.cw);
        code.bind(end);
    }

    /// [`emit_instance_test`] of a type operand, whose class constant a written `is` names.
    pub(super) fn emit_instance_check(
        &mut self,
        internal: &str,
        type_operand: Ty,
        code: &mut CodeBuilder,
    ) {
        match self.ir.type_check_role(type_operand) {
            Some(role) => emit_intrinsic_instance_test(self.cw, code, role),
            None => {
                let class = self.cw.type_operand_class_ref(internal);
                code.instance_of(class);
            }
        }
    }

    /// A value `!is`: kotlinc negates the 0/1 instance result with a branch, not an `ixor`.
    pub(super) fn emit_negated_instance_result(&mut self, code: &mut CodeBuilder) {
        let instance = code.new_label();
        let end = code.new_label();
        code.ifne(instance);
        code.push_int(1, self.cw);
        code.goto(end);
        code.bind(instance);
        code.push_int(0, self.cw);
        code.bind(end);
    }

    /// The `TypeIntrinsics` cast a written `as` of `expression` to `type_operand` needs, if any.
    /// A cast's class constant: the operand of a written `as`, or a compiler-inserted narrowing
    /// that kotlinc maps as an implicit cast.
    fn cast_class_ref(&mut self, expression: ExprId, internal: &str) -> u16 {
        if self.ir.written_casts.contains(&expression) {
            self.cw.type_operand_class_ref(internal)
        } else {
            self.cw.class_ref(internal)
        }
    }

    fn written_cast_intrinsic(
        &self,
        expression: ExprId,
        type_operand: Ty,
    ) -> Option<TypeCheckRole> {
        self.ir
            .type_check_role(type_operand)
            .filter(|_| self.ir.written_casts.contains(&expression))
    }

    /// Whether `expression` is a written `as` that the checker proved an upcast of a native
    /// unsigned value to a supertype (`13u as Comparable<UInt>`, `x as Any`,
    /// `nullable as Comparable<UInt>`).
    fn is_written_unsigned_upcast(
        &self,
        expression: ExprId,
        semantic_arg: Ty,
        type_operand: Ty,
    ) -> bool {
        self.ir.written_casts.contains(&expression)
            && matches!(
                self.ir.expr(expression),
                IrExpr::TypeOp {
                    op: IrTypeOp::Cast | IrTypeOp::CastNonNull,
                    upcast: true,
                    ..
                }
            )
            && semantic_arg.non_null().is_unsigned()
            // `x as UInt` of an operand that holds the box (a generic `T` bound to `UInt`) is a
            // cast to the value class itself: the box is still cast and read, never left as is.
            && !type_operand.non_null().is_unsigned()
            // kotlinc keeps no null check on a nullable unsigned cast to a non-null supertype
            // ([`Quirk::NullableBoxedValueClassCastToSupertypeKeepsNull`]); fixed, the cast keeps
            // the check that rejects a `null`.
            && (!semantic_arg.is_nullable()
                || type_operand.is_nullable()
                || self
                    .ir
                    .reference
                    .has(Quirk::NullableBoxedValueClassCastToSupertypeKeepsNull))
    }

    /// Mark a written cast's own line ahead of its check, once its operand is converted, as
    /// kotlinc does.
    fn mark_written_cast_check(&mut self, cast: ExprId, code: &mut CodeBuilder) {
        if self.ir.written_casts.contains(&cast) {
            self.mark_expression_start(cast, code);
        }
    }

    /// kotlinc's `TypeIntrinsics.checkcast` for a non-safe cast to a mutable collection or a
    /// function type.
    fn emit_intrinsic_cast(
        &mut self,
        internal: &str,
        intrinsic: TypeCheckRole,
        code: &mut CodeBuilder,
    ) {
        match cast(intrinsic) {
            CastCheck::Call { call, checkcast } => {
                emit_type_intrinsic_call(self.cw, code, &call);
                if checkcast {
                    let class = self.cw.type_operand_class_ref(internal);
                    code.checkcast(class);
                }
            }
            CastCheck::SuspendFunction { arity } => {
                let class =
                    self.cw
                        .class_ref(&krusty::jvm::names::function_interface_internal_name(
                            usize::from(arity),
                        ));
                code.checkcast(class);
            }
        }
    }

    /// The null check a non-null cast of `arg`, emitted at `physical_arg`, writes.
    pub(super) fn non_null_cast_check(
        &self,
        cast: ExprId,
        arg: ExprId,
        physical_arg: Ty,
    ) -> NonNullCastCheck {
        // kotlinc's `TypeOperatorLowering` checks a written cast of a primitive operand as well:
        // it boxes the value it tests. A compiler-inserted conversion of a primitive has no null
        // to find.
        let cannot_be_null = if physical_arg.is_jvm_scalar() {
            !self.ir.written_casts.contains(&cast)
                || self.definitely_non_null(arg)
                || self.value_class_upcast(cast, arg)
        } else {
            self.semantic_non_null(arg)
        };
        if cannot_be_null {
            NonNullCastCheck::Unchecked
        } else if self.rereadable_operand(arg)
            && !self.operand_narrowing_changes_class(cast, physical_arg)
        {
            NonNullCastCheck::Reread
        } else {
            NonNullCastCheck::Temporary
        }
    }

    /// Whether `arg` reads a stable binding, so that the cast can read it again after the check.
    /// Boxing that read for the cast is repeated with it.
    fn rereadable_operand(&self, arg: ExprId) -> bool {
        let read = match self.ir.expr(arg) {
            IrExpr::Call { args, .. } if is_value_class_box_result(self.ir, arg) => args[0],
            _ => arg,
        };
        // Value-class lowering rewrites the read into its box in place, so the stability of the
        // read may be recorded on either node.
        [arg, read].iter().any(|node| {
            self.ir.binding_read_stability.get(node) == Some(&IrBindingStability::Stable)
        }) && matches!(self.ir.expr(read), IrExpr::GetValue(_))
    }

    /// Whether `cast` widens a value class to a type it already has, which kotlinc answers with
    /// the operand itself.
    fn value_class_upcast(&self, cast: ExprId, arg: ExprId) -> bool {
        matches!(self.ir.expr(cast), IrExpr::TypeOp { upcast: true, .. })
            && self
                .ir
                .logical_type(arg)
                .is_some_and(|ty| ty.is_unsigned() || self.is_value_class_ty(&ty))
    }

    /// Whether flow narrowed the operand of the written cast `cast` to a type of another run-time
    /// class than the one it is stored as. kotlinc then keeps the implicit cast on the operand, so
    /// the null check reads a snapshot; a narrowing within one class (`List<String>?` to
    /// `MutableList<*>`) leaves a plain read of the binding.
    fn operand_narrowing_changes_class(&self, cast: ExprId, physical_arg: Ty) -> bool {
        let IrExpr::TypeOp {
            narrowed_operand: Some(narrowed),
            ..
        } = self.ir.expr(cast)
        else {
            return false;
        };
        krusty::jvm::names::instanceof_internal_name(*narrowed)
            != krusty::jvm::names::instanceof_internal_name(physical_arg)
    }

    /// Whether a reference-array cast of `semantic_arg` to `type_operand` is a plain coercion,
    /// which declares no null-check temporary.
    fn is_compatible_reference_array_cast(&self, semantic_arg: Ty, type_operand: Ty) -> bool {
        semantic_arg.non_null().is_reference_array()
            && crate::array_casts::compatible(
                semantic_arg,
                type_operand,
                &crate::array_casts::TypeParameters::at(
                    self.ir,
                    [self.function, self.type_parameter_function],
                    self.static_owner,
                    self.classifiers,
                ),
                &self.dispatch_classifiers,
            )
    }

    /// The same decision as above, made before the operand is emitted, from its logical type.
    fn casts_reference_array_without_check(&self, arg: ExprId, type_operand: Ty) -> bool {
        let semantic_arg = self
            .ir
            .logical_type(arg)
            .unwrap_or_else(|| self.value_ty(arg));
        self.is_compatible_reference_array_cast(semantic_arg, type_operand)
    }

    /// Emit a non-null cast to a Kotlin primitive (`x as Long`) leaving its wrapper box on the
    /// stack for a reference consumer (such as `StringConcatFactory`): the null check and
    /// `checkcast` still run, and only the trailing unbox is omitted.
    pub(super) fn emit_non_null_cast_box(
        &mut self,
        expression: ExprId,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        let IrExpr::TypeOp {
            op: IrTypeOp::CastNonNull,
            arg,
            type_operand,
            ..
        } = *self.ir.expr(expression)
        else {
            return None;
        };
        let jvm_ty = ir_ty_to_jvm(&type_operand);
        if !jvm_ty.is_jvm_scalar()
            || self.is_carried_value(type_operand)
            || self.value_ty(arg).is_jvm_scalar()
        {
            return None;
        }
        let boxed = semantic_scalar_adapter(type_operand.non_null(), jvm_ty).boxed_ref()?;
        let internal = self.type_operation_class_name(expression, type_operand);
        self.emit_type_operation_now(
            TypeOperation {
                expression,
                op: IrTypeOp::CastNonNull,
                arg,
                type_operand,
                jvm_ty,
                internal: &internal,
                unbox_scalar: false,
            },
            code,
        );
        Some(boxed)
    }

    fn emit_non_null_cast(
        &mut self,
        operation: TypeOperation<'_>,
        physical_arg: Ty,
        semantic_arg: Ty,
        code: &mut CodeBuilder,
    ) {
        let TypeOperation {
            expression,
            arg,
            type_operand,
            jvm_ty,
            internal,
            unbox_scalar,
            ..
        } = operation;
        let target_semantic = type_operand.non_null();
        let identical_scalar = physical_arg.is_jvm_scalar()
            && jvm_ty.is_jvm_scalar()
            && semantic_arg.non_null() == target_semantic;
        if identical_scalar
            && (!self.ir.written_casts.contains(&expression)
                || self.value_class_upcast(expression, arg))
        {
            return;
        }

        // Checked IR facts suppress a guard before its message/method constants are interned.
        // Facts that arise only in emitted control flow remain the responsibility of the finished
        // classfile CFG pass.
        let check = self.non_null_cast_check(expression, arg, physical_arg);
        // A source scalar first crosses the reference boundary as its own box. A cast to another
        // scalar must then fail the target wrapper check instead of becoming a numeric conversion.
        if physical_arg.is_jvm_scalar() {
            // An inlined operand leaves the line forgotten; kotlinc re-marks the operand's own line
            // before boxing it for the cast's null-check temporary, keeping the cast's row at the
            // `checkcast` that follows.
            let operand = self.slot_operand(arg);
            if check != NonNullCastCheck::Unchecked
                && (crate::line_numbers::realizes_inlined_call(self.ir, operand)
                    || crate::line_numbers::is_bytecode_inlined_call(self.ir, operand))
            {
                if let Some(line) = self.ir.source_line(operand).filter(|&line| line != 0) {
                    self.mark_expression_line(operand, line, code);
                }
            }
            box_prim_free(
                self.cw,
                code,
                semantic_scalar_adapter(semantic_arg, physical_arg),
            );
        }
        let physical_internal = if physical_arg.is_jvm_scalar() {
            semantic_scalar_adapter(semantic_arg, physical_arg)
                .boxed_ref()
                .map(krusty::jvm::names::instanceof_internal_name)
        } else {
            Some(krusty::jvm::names::instanceof_internal_name(physical_arg))
        };
        if check != NonNullCastCheck::Unchecked {
            let reread = check == NonNullCastCheck::Reread;
            // kotlinc binds the operand to a temporary that the check and the cast both read, and
            // its optimizer folds that into a `dup`, except in a body kept for inlining with its
            // suspension markers, which keeps the written `store`/`load` pair.
            // The check block carries the cast's own line. When that line differs from the
            // operand's, it sits between the temporary's store and its first load, which keeps
            // the pair from folding.
            let cast_line = self.ir.source_line(expression).filter(|&line| {
                check == NonNullCastCheck::Temporary
                    && line != 0
                    && code
                        .current_line()
                        .is_some_and(|current| current != line as u16)
            });
            // Otherwise the check is kotlinc's `checkNotNull` call over the operand: it marks the
            // cast's line where it starts, which an inlined operand's body ahead of it has left
            // behind.
            if cast_line.is_none() {
                self.mark_line_before_operands(expression, code);
            }
            let kept_temporary = (check == NonNullCastCheck::Temporary
                && (self.keeps_marked_body || cast_line.is_some()))
            .then(|| {
                // A primitive operand has been boxed by now, so the temporary holds the box.
                let stacked = physical_arg
                    .is_jvm_scalar()
                    .then(|| semantic_scalar_adapter(semantic_arg, physical_arg).boxed_ref())
                    .flatten()
                    .unwrap_or(physical_arg);
                self.spill_operand(arg, stacked, code)
            });
            if let Some((slot, ty, _)) = kept_temporary {
                if let Some(line) = cast_line {
                    self.mark_expression_line(expression, line, code);
                }
                load(ty, slot, code);
            } else if !reread {
                code.dup();
            }
            code.push_string(
                &format!(
                    "null cannot be cast to non-null type {}",
                    self.rendered_cast_target(
                        target_semantic,
                        self.written_parameter_names(expression)
                    )
                ),
                self.cw,
            );
            let check = self.cw.methodref(
                "kotlin/jvm/internal/Intrinsics",
                "checkNotNull",
                "(Ljava/lang/Object;Ljava/lang/String;)V",
            );
            code.invokestatic(check, 2, 0);
            if reread {
                self.emit_type_op_operand(arg, code);
                if physical_arg.is_jvm_scalar() {
                    box_prim_free(
                        self.cw,
                        code,
                        semantic_scalar_adapter(semantic_arg, physical_arg),
                    );
                }
            }
            if let Some((slot, ty, lease)) = kept_temporary {
                load(ty, slot, code);
                self.release_temporary(lease);
            }
        }
        self.mark_written_cast_check(expression, code);
        // Written `as` casts always emit `checkcast` so `RedundantCheckCast` owns elimination
        // (retaining `this as T` / `this as C` under `"fake"` and casts in reified inline bodies,
        // plus casts to `java/lang/Object` from narrower types). Compiler-inserted non-null casts
        // skip `checkcast` when the operand already has the target class.
        if let Some(intrinsic) = self.written_cast_intrinsic(expression, type_operand) {
            self.emit_intrinsic_cast(internal, intrinsic, code);
        } else if self.ir.written_casts.contains(&expression)
            || physical_internal.as_deref() != Some(internal)
        {
            let class = self.cast_class_ref(expression, internal);
            code.checkcast(class);
        }
        // A successful non-null cast to a Kotlin scalar produces its value representation, which
        // a discarded cast has no consumer for or a reference consumer keeps boxed.
        if unbox_scalar && jvm_ty.is_jvm_scalar() && !self.erased_results.contains(&expression) {
            unbox_prim_from(
                self.cw,
                code,
                Ty::obj(internal),
                semantic_scalar_adapter(target_semantic, jvm_ty),
            );
        }
    }

    /// A cast target as kotlinc's IR renderer spells it in
    /// `null cannot be cast to non-null type …`, where a class in the root package reads
    /// `<root>.Token`.
    fn rendered_cast_target(
        &self,
        ty: Ty,
        names: Option<&krusty::ir::CastParameterNames>,
    ) -> String {
        self.ir.rendered_cast_target(
            ty,
            names,
            &|function| {
                Some(
                    self.ir
                        .foreign_template_facade(function)
                        .unwrap_or_else(|| krusty::types::type_name(&self.facade)),
                )
            },
            true,
        )
    }

    /// A reified cast target the inliner substitutes renders through the same IR renderer.
    pub(super) fn rendered_inlined_cast_target(&self, ty: Ty) -> String {
        self.rendered_cast_target(ty, None)
    }

    /// The parameter names the checker recorded for the function types a written cast spells.
    fn written_parameter_names(
        &self,
        expression: ExprId,
    ) -> Option<&krusty::ir::CastParameterNames> {
        match self.ir.expr(expression) {
            IrExpr::TypeOp {
                parameter_names, ..
            } => parameter_names.as_deref(),
            _ => None,
        }
    }

    /// Emit an implicit coercion's producer exactly as ordinary type-operation emission does, but
    /// leave its consumer-side adaptation pending. Copied inline-result boundaries use the
    /// returned physical type to finish that adaptation after their debug locals have closed.
    pub(super) fn emit_implicit_coercion_operand(
        &mut self,
        arg: ExprId,
        type_operand: Ty,
        code: &mut CodeBuilder,
    ) -> (Ty, Ty) {
        let reference_target = !ir_ty_to_jvm(&stored_value_ty(type_operand)).is_jvm_scalar();
        if let Some(read) = self.boxed_trailing_read(arg).filter(|_| reference_target) {
            // A boxed inlined value reaches a reference consumer as the box its slot holds.
            self.boxed_scalar_reads.insert(read);
            let beneath = self.beneath_scalar_coercions(arg);
            let produced =
                self.emit_implicit_coercion_reference_operand(beneath, type_operand, code);
            self.boxed_scalar_reads.remove(&read);
            return produced;
        }
        if reference_target {
            return self.emit_implicit_coercion_reference_operand(arg, type_operand, code);
        }
        let arg = self.unboxed_reference_source(arg, type_operand);
        self.emit_type_op_operand(arg, code)
    }

    /// `arg` without the implicit coercions to a scalar around it.
    fn beneath_scalar_coercions(&self, mut arg: ExprId) -> ExprId {
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: inner,
            type_operand,
            ..
        } = self.ir.expr(arg)
        {
            if !ir_ty_to_jvm(&stored_value_ty(*type_operand)).is_jvm_scalar() {
                break;
            }
            arg = *inner;
        }
        arg
    }

    /// The read a reference consumer takes the box of: the trailing read of `arg`, also beneath an
    /// implicit coercion to a scalar, which a boxed slot's reader would otherwise unbox and box again.
    fn boxed_trailing_read(&self, arg: ExprId) -> Option<ExprId> {
        let mut value = arg;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: inner,
            type_operand,
            ..
        } = self.ir.expr(value)
        {
            if !ir_ty_to_jvm(&stored_value_ty(*type_operand)).is_jvm_scalar() {
                break;
            }
            value = *inner;
        }
        let read = self.trailing_value_read(value)?;
        (value == arg || self.boxed_scalar_value_read(value).is_some()).then_some(read)
    }

    /// An Object consumer takes an ordinary block's checked call result in its declaration slot.
    /// Keep statements and their scopes in place while deferring the narrowing of the tail.
    fn emit_object_block_result(&mut self, block: ExprId, code: &mut CodeBuilder) -> Option<Ty> {
        let mut expression = block;
        let mut has_statements = false;
        while let IrExpr::Block {
            stmts,
            value: Some(value),
        } = self.ir.expr(expression)
        {
            if self.ir.is_inline_copy(expression)
                || self.ir.is_inline_result_boundary(expression)
                || self.ir.external_inline_expansions.contains(&expression)
                || self.ir.external_frame_closes.contains_key(&expression)
                || self.transformed_result(expression).is_some()
                || crate::line_numbers::marks_line_at_start(self.ir, expression)
            {
                return None;
            }
            has_statements |= !stmts.is_empty();
            expression = *value;
        }
        let Some(super::operand_representation::ErasedResult::Coerced { slot, .. }) =
            self.erased_reference_result(expression)
        else {
            return None;
        };
        if !has_statements {
            return Some(self.emit_consumed_operand(expression, code));
        }
        let inserted = self.erased_results.insert(expression);
        self.emit_value(block, code);
        if inserted {
            self.erased_results.remove(&expression);
        }
        Some(slot)
    }

    /// An inlined body with statements that ends in a function value's invocation leaves the
    /// erased result to the coercion over the body, so the cast follows the body and takes the
    /// call's line.
    fn emit_invocation_block_result(
        &mut self,
        block: ExprId,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        let IrExpr::Block {
            stmts,
            value: Some(result),
        } = self.ir.expr(block)
        else {
            return None;
        };
        let result = *result;
        if stmts.is_empty()
            || !self.block_ends_in_invocation(block)
            || !matches!(
                self.erased_reference_result(result),
                Some(super::operand_representation::ErasedResult::Invocation)
            )
        {
            return None;
        }
        let inserted = self.erased_results.insert(result);
        self.emit_value(block, code);
        if inserted {
            self.erased_results.remove(&result);
        }
        Some(Ty::obj("java/lang/Object"))
    }

    /// A reference target's operand, as [`Self::emit_implicit_coercion_operand`] emits it.
    fn emit_implicit_coercion_reference_operand(
        &mut self,
        arg: ExprId,
        type_operand: Ty,
        code: &mut CodeBuilder,
    ) -> (Ty, Ty) {
        if ir_ty_to_jvm(&type_operand).non_null() == Ty::obj("java/lang/Object") {
            if let Some(slot) = self.emit_object_block_result(arg, code) {
                return (slot, slot);
            }
        }
        if self.erased_reference_result(arg).is_some() {
            // A reference target materializes an erased result at its own type, so the result's
            // narrowing to the substituted type is not written first.
            let source = self.emit_consumed_operand(arg, code);
            return (source, source);
        }
        if let Some(source) = self.emit_invocation_block_result(arg, code) {
            return (source, source);
        }
        if !self.is_elvis_safe_call_selector(arg) {
            if let Some(source) = self.emit_erased_invocation_box(arg, type_operand, code) {
                return (source, source);
            }
        }
        // A reference target reads an erased result narrowed to a scalar as the callee returned
        // it: kotlinc coerces the `Object` slot straight to the consumer and never unboxes it.
        match self.erased_scalar_result(arg) {
            Some((call, slot)) => {
                self.emit_value(call, code);
                (slot, slot)
            }
            None => match self.emit_boxed_call_reference(arg, code) {
                Some(wrapper) => (wrapper, wrapper),
                // A smart cast reaches this coercion unnarrowed; it materializes the value at
                // its own type.
                None => match self.consumed_implicit_cast_operand(arg) {
                    Some(operand) => {
                        let source = self.emit_consumed_operand(operand, code);
                        (source, source)
                    }
                    None => {
                        let arg = self.unboxed_reference_source(arg, type_operand);
                        if let Some(wrapper) = self.emit_retained_wrapper(arg, code) {
                            return (wrapper, wrapper);
                        }
                        if let Some(wrapper) = self.emit_retained_array_element(arg, code) {
                            return (wrapper, wrapper);
                        }
                        self.emit_type_op_operand(arg, code)
                    }
                },
            },
        }
    }

    /// Whether `arg` is the operand of a numeric conversion call the checker recorded
    /// (`IrBuiltinCallKind::NumericConversion`), as opposed to an operand an operator widens.
    fn is_numeric_conversion_operand(&self, arg: ExprId) -> bool {
        self.ir.builtin_calls.iter().any(|(&conversion, call)| {
            call.kind == krusty::ir::IrBuiltinCallKind::NumericConversion
                && matches!(self.ir.expr(conversion), IrExpr::TypeOp { arg: operand, .. } if *operand == arg)
        })
    }

    pub(super) fn returns_erased_generic_unit(&self, call: ExprId) -> bool {
        self.default_call_operands
            .returns_erased_generic_unit(self.ir, call)
    }

    /// Whether `expression` is a call's or property read's result: the call, or the coercion from
    /// the declared result of either to its use-site type.
    fn is_call_result(&self, expression: ExprId) -> bool {
        matches!(self.ir.expr(expression), IrExpr::Call { .. })
            || self.ir.declaration_result_coercions.contains(&expression)
            || self.ir.jvm_external_result_coercions.contains(&expression)
    }

    pub(super) fn emit_implicit_coercion(
        &mut self,
        arg: ExprId,
        type_operand: Ty,
        physical_arg: Ty,
        code: &mut CodeBuilder,
    ) {
        let adapted =
            crate::annotation_kclass::adapt_read_kclass(self.cw, code, type_operand, physical_arg);
        if adapted != physical_arg {
            return;
        }
        let target = ir_ty_to_jvm(&stored_value_ty(type_operand));
        krusty::trace_compiler!(
            "value_classes",
            "coerce at={physical_arg:?} target={target:?} type_operand={type_operand:?}"
        );
        if physical_arg == Ty::Unit
            && target.is_reference()
            && !self.returns_erased_generic_unit(arg)
        {
            let unit = self.cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
            code.getstatic(unit, 1);
        } else if type_operand == Ty::Unit
            && physical_arg.is_reference()
            && self.is_call_result(arg)
            && !self.returns_erased_generic_unit(arg)
        {
            // A `Unit` call's value is `V` to kotlinc whatever its callee returns: the erased
            // result is popped and `Unit.INSTANCE` read in its place (`StackValue.coerce` to
            // `VOID_TYPE`, then from it). An inlined body's own `Unit` result goes with the `pop`
            // in the later pop propagation.
            code.pop();
            let unit = self.cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
            code.getstatic(unit, 1);
        } else if physical_arg.is_jvm_scalar() && target.is_reference() {
            let semantic = self.ir.logical_type(arg).unwrap_or(physical_arg);
            krusty::trace_compiler!(
                "value_classes",
                "box coercion arg={arg} physical={physical_arg:?} semantic={semantic:?}"
            );
            self.box_scalar_as_reference(semantic, physical_arg, target, code);
        } else if physical_arg.is_reference() && target.is_jvm_scalar() {
            // kotlinc's platform-type assertion hands on its checked value as an `Object`, so the
            // unbox after it goes through `Number` even from a declared wrapper (`Integer!`).
            let checked_platform_value = matches!(
                self.ir.expr(arg),
                IrExpr::NotNullAssert {
                    check: krusty::ir::NullCheck::Named { .. },
                    ..
                }
            );
            let adapter = semantic_scalar_adapter(type_operand, target);
            let converted_source = self
                .ir
                .logical_type(arg)
                .and_then(|logical| numeric_unbox_source(logical, adapter))
                .filter(|_| physical_arg.is_reference() && self.is_numeric_conversion_operand(arg));
            if let Some(source) = converted_source {
                unbox_number_then_convert(self.cw, code, physical_arg, source, adapter);
            } else if checked_platform_value {
                unbox_prim_from_descriptor(self.cw, code, "Ljava/lang/Object;", adapter);
            } else {
                unbox_prim_from(self.cw, code, physical_arg, adapter);
            }
        } else if physical_arg.is_jvm_scalar() && target.is_jvm_scalar() && physical_arg != target {
            emit_num_conv(physical_arg, target, code);
        } else {
            let cast_at = code.bytes.len();
            let array_temporary_initializer =
                self.operand_lines.array_temporary_initializer == Some(arg);
            let restored_line = (matches!(self.ir.expr(arg), IrExpr::Block { .. })
                || array_temporary_initializer)
                .then(|| self.ir.source_line(arg))
                .flatten()
                .filter(|_| {
                    crate::line_numbers::inlined_call_marks_where_it_starts(self.ir, arg)
                        || self.block_ends_in_invocation(arg)
                })
                .map(|line| self.mapped_expression_line(arg, line));
            let restored = implicit_reference_coercion::emit(
                self.ir.expr(arg),
                physical_arg,
                target,
                restored_line,
                self.cw,
                code,
            );
            if restored {
                self.inline_coercions.note_call_line_restored();
            }
            let regenerated =
                super::local_variable_representation::initializer_constructs_regenerated_anonymous(
                    self.ir, arg,
                );
            let end = u16::try_from(cast_at).ok();
            let extra = u16::try_from(code.bytes.len() - cast_at).ok();
            if let (true, Some(end), Some(extra)) = (regenerated, end, extra) {
                if extra > 0 {
                    code.extend_inline_frame_locals_ending_at(end, extra);
                }
            }
        }
    }

    /// Whether the block's value is a function value's invocation: the callee returned its erased
    /// result to the caller's line, which the narrowing then writes again. A value the body
    /// merely reads back (`also`'s receiver) is not a result of that line.
    fn block_ends_in_invocation(&self, block: ExprId) -> bool {
        let mut tail = block;
        while let IrExpr::Block {
            value: Some(value), ..
        } = self.ir.expr(tail)
        {
            tail = *value;
        }
        matches!(self.ir.expr(tail), IrExpr::InvokeFunction { .. })
    }

    /// Finish a consumer-side inline-result coercion after the copied declaration's locals close.
    /// The producer is already on the operand stack, so this performs only the representation
    /// adaptation that ordinary type-operation emission would apply after evaluating `arg`.
    pub(super) fn emit_deferred_inline_coercion(
        &mut self,
        arg: ExprId,
        type_operand: Ty,
        physical_arg: Ty,
        code: &mut CodeBuilder,
    ) {
        self.emit_implicit_coercion(arg, type_operand, physical_arg, code);
    }

    /// The reference an unboxing coercion reads. kotlinc coerces a value from the type it was
    /// produced at straight to the primitive, so an implicit reference coercion directly beneath
    /// the unbox (`ArrayList<Int>.get` producing `Object`, coerced to `Int!` and then to `int`)
    /// writes no `checkcast` of its own: the unbox reads `Object` and goes through `Number`.
    fn unboxed_reference_source(&self, arg: ExprId, type_operand: Ty) -> ExprId {
        if !ir_ty_to_jvm(&stored_value_ty(type_operand)).is_jvm_scalar() {
            return arg;
        }
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: source,
            type_operand: intermediate,
            ..
        } = self.ir.expr(arg)
        else {
            return arg;
        };
        let source_is_reference = self
            .ir
            .physical_type(*source)
            .map(|ty| ir_ty_to_jvm(&ty))
            .unwrap_or_else(|| self.value_ty(*source))
            .is_reference();
        let intermediate = ir_ty_to_jvm(&stored_value_ty(*intermediate));
        let target = ir_ty_to_jvm(&stored_value_ty(type_operand));
        // An arithmetic operand widened after its unbox (`Int` in a `Long` sum) is one coercion
        // to kotlinc: `Number.longValue`, not `intValue` and `i2l`.
        let widens = self.arithmetic_operand_values.contains(&arg)
            && is_signed_number(intermediate)
            && is_signed_number(target);
        if source_is_reference && (intermediate.is_reference() || widens) {
            *source
        } else {
            arg
        }
    }

    /// Emit a type-operation operand and return its physical stack type plus semantic scalar
    /// identity. Value and branch forms of `is`/`!is` share this boundary so unsigned/value-class
    /// boxing cannot drift between the ordinary and fused emitters.
    /// The value an `instanceof` tests. A compiler-inserted reference narrowing of the operand (a
    /// smart cast) is kotlinc's implicit cast, which only a consumer needing the narrowed type
    /// materializes; `instanceof` accepts any reference, so kotlinc tests the value unnarrowed. A
    /// written `as` keeps its `checkcast`.
    pub(super) fn instance_check_operand(&self, mut operand: ExprId) -> ExprId {
        while let Some(arg) = self.implicit_reference_cast_operand(operand) {
            operand = arg;
        }
        operand
    }

    /// The scalar beneath a coercion that only boxes it for a reference type (`42` as the `Number`
    /// a generic call substituted). A call argument materializes it at the callee's own slot, as
    /// kotlinc's `StackValue.coerce` does: a `checkcast` for a `Number` slot, none for an erased
    /// `Object` one. A carried value class and a declaration-result coercion keep their own
    /// adaptation.
    pub(super) fn boxed_scalar_argument(&self, expression: ExprId) -> Option<ExprId> {
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = &self.ir.exprs[expression as usize]
        else {
            return None;
        };
        let (arg, type_operand) = (*arg, *type_operand);
        // A reference consumer of an array element or a call that already returned this wrapper
        // keeps that reference. Stripping the coercion would unbox it and box a new one.
        if self.retained_array_element(arg).is_some()
            || self.retained_wrapper_producer(arg).is_some()
        {
            return None;
        }
        let logical = self
            .ir
            .logical_type(arg)
            .unwrap_or_else(|| self.value_ty(arg));
        (!ir_ty_to_jvm(&stored_value_ty(type_operand)).is_jvm_scalar()
            && self.value_ty(arg).is_jvm_scalar()
            && !self.is_carried_value(type_operand)
            && !self.is_carried_value(logical)
            && !self.ir.declaration_result_coercions.contains(&expression)
            && self.erased_scalar_result(expression).is_none()
            // A result already coerced from its erased declaration, and a block that runs
            // statements before its value, keep the coercion where they box.
            && !matches!(
                self.ir.expr(arg),
                IrExpr::Block { .. }
                    | IrExpr::TypeOp {
                        op: IrTypeOp::ImplicitCoercion,
                        ..
                    }
            ))
        .then_some(arg)
    }

    /// Whether `type_operand` is a type parameter that a value of a determined class type is read
    /// as: a smart cast, as `value is R` makes of `value`.
    fn narrows_class_to_type_parameter(&self, type_operand: Ty, arg: ExprId) -> bool {
        type_operand.non_null().is_ty_param()
            && self
                .ir
                .logical_type(arg)
                .unwrap_or_else(|| self.value_ty(arg))
                .non_null()
                .obj_internal()
                .is_some()
    }

    /// Whether `arg`'s class is a proper subclass of the non-null class `type_operand` names: the
    /// coercion between them is an upcast, which kotlinc leaves to the consumer's own slot.
    fn upcasts_class_to_supertype(&self, type_operand: Ty, arg: ExprId) -> bool {
        let source = self
            .ir
            .logical_type(arg)
            .unwrap_or_else(|| self.value_ty(arg));
        let (Some(class), Some(ancestor)) = (
            source.non_null().obj_internal(),
            type_operand.non_null().obj_internal(),
        ) else {
            return false;
        };
        class != ancestor
            && crate::member_dispatch::inherits(self.dispatch_classifiers.as_ref(), class, ancestor)
                .unwrap_or(false)
    }

    /// The operand of `expression` when it is a compiler-inserted reference narrowing of a
    /// reference (a smart cast): kotlinc's `IMPLICIT_CAST`, which its codegen emits as the operand
    /// itself (`ExpressionCodegen.visitTypeOperator`), leaving the consumer to materialize it at its
    /// own type. A written `as` is not one.
    ///
    /// A reference narrowed to a type parameter (`value` read as `R` once `value is R`) is the same
    /// smart cast.
    ///
    /// A non-null reference widened to a nullable type is the same: kotlinc inserts no cast for an
    /// upcast, so its consumer materializes the value itself (`S` passed where a generic `T` is
    /// inferred as `V?` reaches the `Object` slot uncast).
    pub(super) fn implicit_reference_cast_operand(&self, expression: ExprId) -> Option<ExprId> {
        let IrExpr::TypeOp {
            op,
            arg,
            type_operand,
            ..
        } = *self.ir.expr(expression)
        else {
            return None;
        };
        let reference_target = !ir_ty_to_jvm(&stored_value_ty(type_operand)).is_jvm_scalar();
        let implicit = match op {
            IrTypeOp::Cast => !self.ir.written_casts.contains(&expression),
            IrTypeOp::ImplicitCoercion => {
                // An erased call result keeps its narrowing: that boundary reads the callee's
                // `Object` result straight into the consumer. A nullability-only widening of it
                // narrows nothing, so its consumer casts it to the slot it fills, if it needs one.
                let widens_nullability = type_operand.is_nullable()
                    && self.value_ty(arg).non_null() == type_operand.non_null();
                (type_operand.is_nullable()
                    || self.narrows_class_to_type_parameter(type_operand, arg)
                    || self.upcasts_class_to_supertype(type_operand, arg))
                    && !self.ir.jvm_storage_coercions.contains(&expression)
                    && !self.ir.declaration_result_coercions.contains(&expression)
                    && (widens_nullability || self.erased_reference_result(arg).is_none())
                    && !self
                        .ir
                        .logical_type(arg)
                        .unwrap_or_else(|| self.value_ty(arg))
                        .admits_null()
            }
            _ => false,
        };
        if reference_target && op == IrTypeOp::ImplicitCoercion {
            if let Some(boxed) = self.reboxed_smart_cast_operand(expression, arg) {
                return Some(boxed);
            }
        }
        // A compiler-inserted cast of a smart-cast primitive to its own wrapper (`x is Int`, then
        // `x` where an `Int?` is expected) is the box the smart cast already reads.
        if reference_target && op == IrTypeOp::Cast && implicit {
            if let Some(boxed) = self.smart_cast_box(arg) {
                return Some(boxed);
            }
        }
        (reference_target && implicit && !self.value_ty(arg).is_jvm_scalar()).then_some(arg)
    }

    /// The box beneath `boxing`, the coercion of `unboxed` back to a reference, when `unboxed` is a
    /// smart cast of that box to a primitive type (see [`Self::smart_cast_box`]).
    fn reboxed_smart_cast_operand(&self, boxing: ExprId, unboxed: ExprId) -> Option<ExprId> {
        self.plain_coercion(boxing)
            .then(|| self.smart_cast_box(unboxed))
            .flatten()
    }

    /// The box a consumer at a reference slot reads for `value`: the box a smart cast to a
    /// primitive tested, whether the cast is read as it is or through the coercion that adapts it
    /// back to a reference. A smart cast read as a reference is that box, whichever consumer reads
    /// it.
    pub(super) fn smart_cast_box_read(&self, value: ExprId) -> Option<ExprId> {
        // Only a coercion that yields a reference reads the box: a scalar one converts the value.
        let mut current = value;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = *self.ir.expr(current)
        {
            if self.value_ty(current).is_jvm_scalar() || !self.plain_coercion(current) {
                break;
            }
            if let Some(boxed) = self.reboxed_smart_cast_operand(current, arg) {
                return Some(boxed);
            }
            current = arg;
        }
        self.smart_cast_box(value)
    }

    /// The box a reference consumer reads in place of `expression` when `expression` is a smart
    /// cast of that box to a primitive type (possibly coerced to the same primitive again). Each
    /// is kotlinc's `IMPLICIT_CAST`, which its codegen emits as the operand itself, so a consumer
    /// at a reference slot reads the box it already has rather than unboxing and boxing it again
    /// (`x` passed to a `T`, or to a function value's `invoke`, once `x is Int`). An erased generic
    /// result narrowed to the primitive is the same: the consumer reads the box the callee
    /// returned.
    pub(super) fn smart_cast_box(&self, expression: ExprId) -> Option<ExprId> {
        // Every coercion keeps the one primitive the box holds: a numeric conversion
        // (`x.toLong()` once `x is Int`) produces a different value, which needs its own box.
        let primitive = ir_ty_to_jvm(&self.value_ty(expression));
        let mut current = expression;
        loop {
            let IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } = *self.ir.expr(current)
            else {
                return None;
            };
            if !primitive.is_jvm_scalar()
                || ir_ty_to_jvm(&self.value_ty(current)) != primitive
                || self.is_carried_value(type_operand)
                || !self.smart_cast_coercion(current, arg)
            {
                return None;
            }
            if !self.value_ty(arg).is_jvm_scalar() {
                let source = self
                    .ir
                    .logical_type(arg)
                    .unwrap_or_else(|| self.value_ty(arg));
                // A nullable primitive's box holds its own primitive (`Int?` converted to `Long`
                // is not the `Long` box); any other source is only narrowed by the smart cast.
                let boxed = ir_ty_to_jvm(&source.non_null());
                return (!self.is_carried_value(source)
                    && (!boxed.is_jvm_scalar() || boxed == primitive))
                    .then_some(arg);
            }
            current = arg;
        }
    }

    /// A coercion that neither adapts a JVM storage slot nor a declaration's own result.
    fn plain_coercion(&self, coercion: ExprId) -> bool {
        !self.ir.jvm_storage_coercions.contains(&coercion)
            && !self.ir.declaration_result_coercions.contains(&coercion)
    }

    /// Whether `coercion` is a smart cast rather than a storage-slot or generic-result boundary:
    /// either a plain coercion or a non-generic declaration result (such as a smart-cast property
    /// read `val n: Int?` narrowed to `Int`) whose operand has not been transformed by suspension.
    fn smart_cast_coercion(&self, coercion: ExprId, arg: ExprId) -> bool {
        if self.plain_coercion(coercion) {
            return true;
        }
        if self.ir.jvm_storage_coercions.contains(&coercion) {
            return false;
        }
        let mut producer = arg;
        while let IrExpr::Block {
            value: Some(value), ..
        } = *self.ir.expr(producer)
        {
            producer = value;
        }
        self.transformed_result(producer).is_none()
            && self
                .ir
                .call_declared_ret
                .get(&producer)
                .is_some_and(|declared| !declared.non_null().is_ty_param())
    }

    /// The value a consumer that materializes it at its own slot reads in place of `expression`:
    /// the operand beneath every smart cast [`Self::implicit_reference_cast_operand`] finds. A
    /// carried value-class or unsigned source stays (its adapter owns that representation); a
    /// compiler-inserted reference cast to a boxed value-class target (`is_boxed_reference_target`)
    /// is an ordinary reference `checkcast` that the consumer materializes at its own slot.
    pub(super) fn consumed_implicit_cast_operand(&self, expression: ExprId) -> Option<ExprId> {
        let mut uncast = None;
        let mut current = expression;
        while let Some(operand) = self.implicit_reference_cast_operand(current) {
            let IrExpr::TypeOp {
                op, type_operand, ..
            } = *self.ir.expr(current)
            else {
                break;
            };
            // A nullable unsigned cast stays with the carrier adapter: it unboxes through the
            // cast's own class (`checkcast UInt; unbox-impl`), which the erased operand beneath
            // does not name.
            let carried_target = self.is_carried_value(type_operand)
                && !(op == IrTypeOp::Cast
                    && self.is_boxed_reference_target(type_operand)
                    && !type_operand.non_null().is_unsigned());
            if carried_target {
                break;
            }
            let source = self
                .ir
                .logical_type(operand)
                .unwrap_or_else(|| self.value_ty(operand));
            if self.is_carried_value(source) {
                if let Some(inner) = self.consumed_implicit_cast_operand(operand) {
                    uncast = Some(inner);
                }
                break;
            }
            uncast = Some(operand);
            current = operand;
        }
        uncast
    }

    /// The operand a store into a slot of type `target` evaluates for `value`. A smart cast is
    /// kotlinc's implicit cast, which the stored slot materializes at its own declared type, so a
    /// reference slot takes the reference operand beneath it.
    pub(super) fn stored_operand(&self, value: ExprId, target: Ty) -> ExprId {
        self.reference_slot_operand(value, target).unwrap_or(value)
    }

    /// The value a consumer that casts at its own declared type reads in place of a smart cast of
    /// `expression`: the operand beneath every smart cast, unless that operand leaves an erased
    /// slot (a shared cell, a generic or suspension result) whose narrowing the cast itself owns,
    /// whether `expression` is that narrowing or a cast over it.
    pub(super) fn uncast_for_declared_consumer(&self, expression: ExprId) -> Option<ExprId> {
        self.consumed_implicit_cast_operand(expression)
            .filter(|&operand| {
                self.erased_reference_result(expression).is_none()
                    && self.erased_reference_result(operand).is_none()
                    && self.transformed_result(operand).is_none()
                    // The success branch of a safe cast writes the cast the safe cast itself is.
                    && !matches!(
                        self.ir.expr(operand),
                        IrExpr::GetValue(slot) if self.safe_cast_locals.contains(slot)
                    )
            })
    }

    /// The reference operand beneath every smart cast of `expression` when a consumer materializes
    /// it into a reference `slot` of another JVM descriptor: [`Self::uncast_for_declared_consumer`]
    /// when it is a reference. The consumer then emits the single `checkcast` required by `slot`
    /// (or none for `java/lang/Object`), while a value already at `slot`'s descriptor keeps its own
    /// type-operation handling (such as `emit_object_block_result`).
    pub(super) fn reference_slot_operand(&self, expression: ExprId, slot: Ty) -> Option<ExprId> {
        if !slot.is_reference()
            || krusty::jvm::names::same_type_descriptor(self.value_ty(expression), slot)
        {
            return None;
        }
        self.uncast_for_declared_consumer(expression)
            .filter(|&uncast| self.value_ty(uncast).is_reference())
    }

    /// The operand of a cast. A function value's `invoke` result reaches the cast in its erased
    /// `Object` slot, as kotlinc's cast consumes it: the cast names the only class, never the
    /// function type's result first. That result is a value class's box (`kotlin/UIntArray`),
    /// whose class a primitive-array value class's own JVM type (`[I`, its carrier) cannot name.
    ///
    /// A smart cast of the operand is kotlinc's implicit cast, which the cast materializes at its own
    /// target: only the cast's `checkcast` is written.
    fn emit_cast_operand(&mut self, operand: ExprId, code: &mut CodeBuilder) -> (Ty, Ty) {
        let operand = self.slot_operand(operand);
        // A cast checks a generic call's erased result itself, whatever scalar the call was
        // typed as.
        let operand = self.scalar_read_of_erased_call(operand).unwrap_or(operand);
        let IrExpr::InvokeFunction { ret, .. } = *self.ir.expr(operand) else {
            return self.emit_type_op_operand(operand, code);
        };
        if matches!(ret, Ty::Unit | Ty::Nothing)
            || !ir_ty_to_jvm(&ret).is_reference()
            || self.transformed_result(operand).is_some()
        {
            return self.emit_type_op_operand(operand, code);
        }
        self.erased_results.insert(operand);
        self.emit_value(operand, code);
        self.erased_results.remove(&operand);
        (
            Ty::obj("java/lang/Object"),
            self.ir.logical_type(operand).unwrap_or(ret),
        )
    }

    pub(super) fn emit_type_op_operand(
        &mut self,
        operand: ExprId,
        code: &mut CodeBuilder,
    ) -> (Ty, Ty) {
        // A suspension point's, or a generic call's, reference result is checked and cast from the
        // erased `Object` slot it leaves: kotlinc narrows it only for a consumer that needs the
        // narrower type, and a type operation's own check and cast are applied to the `Object`.
        if matches!(
            self.erased_reference_result(operand),
            Some(
                super::operand_representation::ErasedResult::Suspension
                    | super::operand_representation::ErasedResult::CopiedSuspension { .. }
                    | super::operand_representation::ErasedResult::BlockSuspension { .. }
                    | super::operand_representation::ErasedResult::BlockValue { .. }
                    | super::operand_representation::ErasedResult::Coerced { .. }
                    | super::operand_representation::ErasedResult::SharedCell { .. }
                    | super::operand_representation::ErasedResult::SharedCellAssertion
            )
        ) || matches!(
            self.erased_reference_result(operand),
            // A checked call result is cast to the checked type first, as kotlinc does; only a
            // call's own unchecked result is cast once, to the type operation's target.
            Some(super::operand_representation::ErasedResult::OverriddenCall { key, .. })
                if !matches!(self.ir.expr(key), IrExpr::NotNullAssert { .. })
        ) {
            let physical = self.emit_consumed_operand(operand, code);
            let semantic = self
                .ir
                .logical_type(operand)
                .unwrap_or_else(|| self.value_ty(operand));
            return (physical, semantic);
        }
        // A call bound to a wider JVM signature than its provider declared leaves that
        // signature's result, which the type operation checks or casts itself.
        if self.transformed_result(operand).is_none() {
            if let Some(slot) = self.erased_override_result(operand) {
                let inserted = self.erased_results.insert(operand);
                self.emit_value(operand, code);
                if inserted {
                    self.erased_results.remove(&operand);
                }
                let semantic = self.ir.logical_type(operand).unwrap_or(slot);
                return (slot, semantic);
            }
        }
        // Any other suspension point the transformer takes leaves its callee's declared result, not
        // the erased result the common IR records.
        let physical = match self.transformed_result(operand) {
            Some(_) => self.value_ty(operand),
            None => self
                .ir
                .physical_type(operand)
                .map(|ty| ir_ty_to_jvm(&ty))
                .unwrap_or_else(|| self.value_ty(operand)),
        };
        let semantic = self.ir.logical_type(operand).unwrap_or(physical);
        self.emit_value(operand, code);
        (physical, semantic)
    }
}

/// kotlinc's `TypeIntrinsics.instanceOf`: an `instanceof` of `class`, or the `TypeIntrinsics`
/// check that replaces it for a mutable collection or a function type. Leaves an `int` 0/1.
pub(super) fn emit_instance_test(
    cw: &mut krusty::jvm::classfile::ClassWriter,
    code: &mut CodeBuilder,
    role: Option<krusty::ir::TypeCheckRole>,
    class: &str,
) {
    match role {
        Some(role) => emit_intrinsic_instance_test(cw, code, role),
        None => {
            let class = cw.class_ref(class);
            code.instance_of(class);
        }
    }
}

fn emit_intrinsic_instance_test(
    cw: &mut krusty::jvm::classfile::ClassWriter,
    code: &mut CodeBuilder,
    role: krusty::ir::TypeCheckRole,
) {
    match instance_check(role) {
        InstanceCheck::Call(call) => emit_type_intrinsic_call(cw, code, &call),
        InstanceCheck::SuspendFunction { arity } => {
            emit_suspend_function_instance_check(cw, code, arity);
        }
    }
}

/// `x is SuspendFunctionN` / `x is suspend (…) -> R`: the marker, then the JVM arity.
///
/// kotlinc keeps the operand for the arity call only when the marker matches, and answers
/// `false` otherwise:
/// `dup; instanceof SuspendFunction; ifeq fail; isFunctionOfArity; goto end; fail: pop; iconst_0`.
fn emit_suspend_function_instance_check(
    cw: &mut krusty::jvm::classfile::ClassWriter,
    code: &mut CodeBuilder,
    arity: u16,
) {
    let fail = code.new_label();
    let end = code.new_label();
    code.dup();
    let marker = cw.class_ref(SUSPEND_FUNCTION_MARKER);
    code.instance_of(marker);
    code.ifeq(fail);
    emit_type_intrinsic_call(cw, code, &function_arity_check(arity));
    code.goto(end);
    code.bind(fail);
    code.pop();
    code.push_int(0, cw);
    code.bind(end);
}

fn emit_type_intrinsic_call(
    cw: &mut krusty::jvm::classfile::ClassWriter,
    code: &mut CodeBuilder,
    call: &IntrinsicCall,
) {
    if let Some(arity) = call.arity {
        code.push_int(i32::from(arity), cw);
    }
    let method = cw.methodref(call.owner(), &call.name, &call.descriptor);
    code.invokestatic(method, if call.arity.is_some() { 2 } else { 1 }, 1);
}

#[cfg(test)]
mod tests {
    use crate::ir_emit::invariant_tests::emit_for_test;
    use crate::ir_emit::EmitRun;
    use krusty::ir::test_support::blank_class;
    use krusty::ir::{IrExpr, IrFile, IrFunction, IrTypeOp};
    use krusty::jvm::classreader::read_method_code;
    use krusty::types::{type_name, Ty};

    fn emit_coerced_cell_bytecode(target: Ty) -> Vec<u8> {
        let mut ir = IrFile::default();
        let holder = ir.add_expr(IrExpr::GetValue(0));
        let cell_read = ir.add_expr(IrExpr::RefGet {
            holder,
            elem: Ty::nullable(Ty::String),
        });
        let coerced = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            cell_read,
            target,
        ));
        let returned = ir.add_expr(IrExpr::Return(Some(coerced)));
        ir.add_fun(IrFunction {
            name: "read".into(),
            params: vec![Ty::obj("kotlin/jvm/internal/Ref$ObjectRef")],
            ret: target,
            body: Some(returned),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        let run = EmitRun::default();
        let classes = emit_for_test(&ir, "TestKt", &run).expect("emitted class");
        let (_, bytes) = classes
            .iter()
            .find(|(name, _)| name == "TestKt")
            .expect("facade class");
        let desc = format!(
            "(Lkotlin/jvm/internal/Ref$ObjectRef;){}",
            crate::ir_emit::declaration_types::ir_type_desc(&target)
        );
        krusty::jvm::classreader::read_method_code(bytes, "read", &desc)
            .expect("read code")
            .code
    }

    #[test]
    fn shared_reference_cell_coerced_to_any_emits_no_checkcast() {
        let code = emit_coerced_cell_bytecode(Ty::nullable(Ty::obj("kotlin/Any")));
        assert!(
            !code.contains(&0xc0),
            "widening Ref$ObjectRef<String?> to Any? must not emit checkcast: {code:?}"
        );
    }

    #[test]
    fn shared_reference_cell_coerced_to_supertype_emits_only_one_checkcast() {
        let code = emit_coerced_cell_bytecode(Ty::nullable(Ty::obj("java/lang/CharSequence")));
        let casts = code.iter().filter(|&&op| op == 0xc0).count();
        assert_eq!(
            casts, 1,
            "widening Ref$ObjectRef<String?> to CharSequence? should cast once: {code:?}"
        );
    }

    #[test]
    fn written_cast_emits_checkcast_and_lets_redundant_pass_keep_this_and_prune_param() {
        let mut ir = IrFile::default();
        let box_name = type_name("demo/Box");
        let mut cls = blank_class("demo/Box");
        cls.declaration_name = Some(krusty::types::ClassifierDeclarationName::TopLevel {
            package: type_name("demo"),
            name: "Box".into(),
        });
        let box_ty = Ty::obj("demo/Box");

        let this_read = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(this_read, box_ty);
        let this_cast = ir.add_expr(IrExpr::type_op(IrTypeOp::CastNonNull, this_read, box_ty));
        ir.written_casts.insert(this_cast);
        let this_ret = ir.add_expr(IrExpr::Return(Some(this_cast)));
        let cast_this = ir.add_fun(IrFunction {
            name: "castThis".into(),
            params: vec![],
            ret: box_ty,
            body: Some(this_ret),
            is_static: false,
            dispatch_receiver: Some(box_name),
            param_checks: vec![],
        });
        cls.methods.push(cast_this);
        ir.add_class(cls);
        krusty::metadata::class_declarations::record_all(&mut ir);

        let param_read = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(param_read, box_ty);
        let param_cast = ir.add_expr(IrExpr::type_op(IrTypeOp::CastNonNull, param_read, box_ty));
        ir.written_casts.insert(param_cast);
        let param_ret = ir.add_expr(IrExpr::Return(Some(param_cast)));
        ir.add_fun(IrFunction {
            name: "castParam".into(),
            params: vec![box_ty],
            ret: box_ty,
            body: Some(param_ret),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        let classes = emit_for_test(&ir, "demo/BoxKt", &EmitRun::default())
            .expect("test emission should succeed");
        let box_bytes = &classes
            .iter()
            .find(|(name, _)| name == "demo/Box")
            .expect("demo/Box class emitted")
            .1;
        let facade_bytes = &classes
            .iter()
            .find(|(name, _)| name == "demo/BoxKt")
            .expect("demo/BoxKt facade emitted")
            .1;

        let cast_this_code = read_method_code(box_bytes, "castThis", "()Ldemo/Box;")
            .expect("castThis method present");
        assert!(
            cast_this_code.code.contains(&0xc0),
            "written cast on `this` must retain `checkcast`: {:?}",
            cast_this_code.code
        );

        let cast_param_code = read_method_code(facade_bytes, "castParam", "(Ldemo/Box;)Ldemo/Box;")
            .expect("castParam method present");
        assert!(
            !cast_param_code.code.contains(&0xc0),
            "written cast on typed parameter must be pruned by RedundantCheckCast: {:?}",
            cast_param_code.code
        );
    }

    /// Emits `fun cast(x: <operand>): <target> = x as <target>` as a written cast and returns the
    /// method's code. `descriptor` is the JVM descriptor the signature erases to.
    fn emit_written_cast(operand: Ty, target: Ty, upcast: bool, descriptor: &str) -> Vec<u8> {
        let mut ir = IrFile::default();
        let read = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(read, operand);
        let cast =
            ir.add_expr(IrExpr::type_op(IrTypeOp::CastNonNull, read, target).with_upcast(upcast));
        ir.written_casts.insert(cast);
        let ret = ir.add_expr(IrExpr::Return(Some(cast)));
        ir.add_fun(IrFunction {
            name: "cast".into(),
            params: vec![operand],
            ret: target,
            body: Some(ret),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });
        let classes = emit_for_test(&ir, "demo/CastKt", &EmitRun::default())
            .expect("test emission should succeed");
        let facade = &classes
            .iter()
            .find(|(name, _)| name == "demo/CastKt")
            .expect("demo/CastKt facade emitted")
            .1;
        read_method_code(facade, "cast", descriptor)
            .expect("cast method present")
            .code
    }

    const CHECKCAST: u8 = 0xc0;

    #[test]
    fn a_written_upcast_of_an_unsigned_value_boxes_it_without_a_checkcast() {
        let code = emit_written_cast(
            Ty::UInt,
            Ty::obj("java/lang/Comparable"),
            true,
            "(I)Ljava/lang/Comparable;",
        );
        assert!(!code.contains(&CHECKCAST), "{code:?}");
    }

    #[test]
    fn a_written_upcast_of_a_nullable_unsigned_value_to_any_emits_nothing() {
        let code = emit_written_cast(
            Ty::nullable(Ty::UInt),
            Ty::obj("kotlin/Any"),
            true,
            "(Lkotlin/UInt;)Ljava/lang/Object;",
        );
        assert!(!code.contains(&CHECKCAST), "{code:?}");
    }

    #[test]
    fn a_written_upcast_of_a_nullable_unsigned_value_keeps_its_checkcast_but_no_null_check() {
        let code = emit_written_cast(
            Ty::nullable(Ty::UInt),
            Ty::obj("java/lang/Comparable"),
            true,
            "(Lkotlin/UInt;)Ljava/lang/Comparable;",
        );
        // `aload_0; checkcast; areturn`: no `dup` and no `checkNotNull` call around the cast.
        assert_eq!(code[0], 0x2a, "{code:?}");
        assert_eq!(code[1], CHECKCAST, "{code:?}");
        assert_eq!(code.len(), 5, "{code:?}");
    }

    #[test]
    fn a_nullable_unsigned_cast_to_any_keeps_its_null_check_once_the_defect_is_fixed() {
        use krusty::kotlin_version::{KotlinVersion, QuirkFixes, ReferenceProfile};
        let emit = |fixes: QuirkFixes| {
            let mut ir = IrFile::default();
            ir.reference = ReferenceProfile::new(KotlinVersion::V2_5_0, fixes);
            let read = ir.add_expr(IrExpr::GetValue(0));
            ir.set_logical_type(read, Ty::nullable(Ty::UInt));
            let cast = ir.add_expr(
                IrExpr::type_op(IrTypeOp::CastNonNull, read, Ty::obj("kotlin/Any"))
                    .with_upcast(true),
            );
            ir.written_casts.insert(cast);
            let ret = ir.add_expr(IrExpr::Return(Some(cast)));
            ir.add_fun(IrFunction {
                name: "cast".into(),
                params: vec![Ty::nullable(Ty::UInt)],
                ret: Ty::obj("kotlin/Any"),
                body: Some(ret),
                is_static: true,
                dispatch_receiver: None,
                param_checks: vec![],
            });
            let classes = emit_for_test(&ir, "demo/CastKt", &EmitRun::default())
                .expect("test emission should succeed");
            let facade = &classes
                .iter()
                .find(|(name, _)| name == "demo/CastKt")
                .expect("demo/CastKt facade emitted")
                .1;
            read_method_code(facade, "cast", "(Lkotlin/UInt;)Ljava/lang/Object;")
                .expect("cast method present")
                .code
        };
        let reproduced = emit(QuirkFixes::NONE);
        let fixed = emit(QuirkFixes::all(krusty::kotlin_version::QuirkKind::Defect));
        // Reproduced, nothing is emitted; fixed, the operand is checked for null first.
        assert_eq!(reproduced, vec![0x2a, 0xb0], "{reproduced:?}");
        assert!(fixed.len() > reproduced.len(), "{fixed:?}");
    }

    #[test]
    fn a_written_cast_of_an_unsigned_value_to_its_own_type_is_not_boxed() {
        let code = emit_written_cast(Ty::UInt, Ty::UInt, true, "(I)I");
        // `iload_0; ireturn`: the unsigned carrier is returned as it is.
        assert_eq!(code, vec![0x1a, 0xac], "{code:?}");
    }

    #[test]
    fn a_written_upcast_of_another_operand_keeps_its_checkcast() {
        let code = emit_written_cast(
            Ty::obj("java/lang/String"),
            Ty::obj("kotlin/Any"),
            true,
            "(Ljava/lang/String;)Ljava/lang/Object;",
        );
        assert!(code.contains(&CHECKCAST), "{code:?}");
    }

    #[test]
    fn an_unsigned_cast_the_checker_did_not_prove_an_upcast_keeps_its_checkcast() {
        let code = emit_written_cast(
            Ty::UInt,
            Ty::obj("java/lang/Comparable"),
            false,
            "(I)Ljava/lang/Comparable;",
        );
        assert!(code.contains(&CHECKCAST), "{code:?}");
    }

    #[test]
    fn boxed_value_class_smart_casts_materialize_only_at_reference_consumer_slots() {
        let mut ir = IrFile::default();
        let any_ty = Ty::obj("java/lang/Object");
        let v_ty = Ty::obj("demo/V");
        let i_ty = Ty::obj("demo/I");
        let holder_ty = Ty::obj("demo/Holder");

        let mut v_cls = blank_class("demo/V");
        v_cls.declaration_name = Some(krusty::types::ClassifierDeclarationName::TopLevel {
            package: type_name("demo"),
            name: "V".into(),
        });
        v_cls.is_value = true;
        v_cls
            .fields
            .push(krusty::ir::IrField::new("x".into(), Ty::Int));
        v_cls.properties.push(krusty::ir::IrProperty {
            name: "x".into(),
            origin: krusty::ir::IrPropertyOrigin::Declaration,
            declaration_span: None,
            diagnostic_span: None,
            getter_diagnostic_span: None,
            setter_diagnostic_span: None,
            context_params: Vec::new(),
            source_order: 0,
            decl_line: 0,
            accessor_lines: Default::default(),
            ty: Ty::Int,
            type_params: Vec::new(),
            visibility: krusty::types::Visibility::Public,
            return_value_status: Default::default(),
            annotations: Box::new([]),
            initializer: None,
            has_constant_initializer: false,
            storage_ty: None,
            backing_field: Some(0),
            is_var: false,
            is_open: false,
            dispatched: false,
            modifiers: Default::default(),
            delegate_field: None,
            is_private: false,
            setter_visibility: krusty::types::Visibility::Public,
            getter: None,
            setter: None,
            needs_access_bridge: false,
            accessor_annotations: Default::default(),
        });
        ir.add_class(v_cls);

        let mut i_cls = blank_class("demo/I");
        i_cls.declaration_name = Some(krusty::types::ClassifierDeclarationName::TopLevel {
            package: type_name("demo"),
            name: "I".into(),
        });
        ir.add_class(i_cls);

        let mut holder_cls = blank_class("demo/Holder");
        holder_cls.declaration_name = Some(krusty::types::ClassifierDeclarationName::TopLevel {
            package: type_name("demo"),
            name: "Holder".into(),
        });
        holder_cls
            .fields
            .push(krusty::ir::IrField::new("f".into(), any_ty));
        let holder_class_id = ir.add_class(holder_cls);
        krusty::metadata::class_declarations::record_all(&mut ir);

        let make_smart_cast_to_v = |ir: &mut IrFile| {
            let read = ir.add_expr(IrExpr::GetValue(0));
            ir.add_expr(IrExpr::type_op(IrTypeOp::Cast, read, v_ty))
        };

        // `fun retAny(x: Any): Any = x /* smart-cast to V */`
        let ret_any_val = make_smart_cast_to_v(&mut ir);
        let ret_any_body = ir.add_expr(IrExpr::Return(Some(ret_any_val)));
        ir.add_fun(IrFunction {
            name: "retAny".into(),
            params: vec![any_ty],
            ret: any_ty,
            body: Some(ret_any_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        // `fun retNullableAny(x: Any): Any? = x /* smart-cast to V, widened to Any? */`
        let nullable_inner = make_smart_cast_to_v(&mut ir);
        let nullable_coerced = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            nullable_inner,
            Ty::nullable(any_ty),
        ));
        let ret_nullable_body = ir.add_expr(IrExpr::Return(Some(nullable_coerced)));
        ir.add_fun(IrFunction {
            name: "retNullableAny".into(),
            params: vec![any_ty],
            ret: Ty::nullable(any_ty),
            body: Some(ret_nullable_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        // `fun retSuper(x: Any): I = x /* smart-cast to V */`
        let ret_super_val = make_smart_cast_to_v(&mut ir);
        let ret_super_body = ir.add_expr(IrExpr::Return(Some(ret_super_val)));
        ir.add_fun(IrFunction {
            name: "retSuper".into(),
            params: vec![any_ty],
            ret: i_ty,
            body: Some(ret_super_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        // `fun localAny(x: Any): Any { val local: Any = x /* smart-cast to V */; return local }`
        let local_init = make_smart_cast_to_v(&mut ir);
        let local_decl = ir.add_expr(IrExpr::Variable {
            index: 1,
            ty: any_ty,
            init: Some(local_init),
            named: true,
        });
        let local_read = ir.add_expr(IrExpr::GetValue(1));
        let local_ret = ir.add_expr(IrExpr::Return(Some(local_read)));
        let local_body = ir.add_expr(IrExpr::Block {
            stmts: vec![local_decl, local_ret],
            value: None,
        });
        ir.add_fun(IrFunction {
            name: "localAny".into(),
            params: vec![any_ty],
            ret: any_ty,
            body: Some(local_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        // `fun assignAny(x: Any): Any { var y: Any = x; y = x /* smart-cast to V */; return y }`
        let var_init = ir.add_expr(IrExpr::GetValue(0));
        let var_decl = ir.add_expr(IrExpr::Variable {
            index: 1,
            ty: any_ty,
            init: Some(var_init),
            named: true,
        });
        let assign_val = make_smart_cast_to_v(&mut ir);
        let assign_stmt = ir.add_expr(IrExpr::SetValue {
            var: 1,
            value: assign_val,
        });
        let var_read = ir.add_expr(IrExpr::GetValue(1));
        let var_ret = ir.add_expr(IrExpr::Return(Some(var_read)));
        let assign_body = ir.add_expr(IrExpr::Block {
            stmts: vec![var_decl, assign_stmt, var_ret],
            value: None,
        });
        ir.add_fun(IrFunction {
            name: "assignAny".into(),
            params: vec![any_ty],
            ret: any_ty,
            body: Some(assign_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        // `fun fieldAny(x: Any, holder: Holder) { holder.f = x /* smart-cast to V */ }`
        let holder_recv = ir.add_expr(IrExpr::GetValue(1));
        let field_val = make_smart_cast_to_v(&mut ir);
        let field_write = ir.add_expr(IrExpr::SetField {
            receiver: holder_recv,
            class: holder_class_id,
            index: 0,
            value: field_val,
        });
        let field_ret = ir.add_expr(IrExpr::Return(None));
        let field_body = ir.add_expr(IrExpr::Block {
            stmts: vec![field_write, field_ret],
            value: None,
        });
        ir.add_fun(IrFunction {
            name: "fieldAny".into(),
            params: vec![any_ty, holder_ty],
            ret: Ty::Unit,
            body: Some(field_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        // `fun writtenCastToV(x: Any): Any = x as V`
        let written_read = ir.add_expr(IrExpr::GetValue(0));
        let written_cast = ir.add_expr(IrExpr::type_op(IrTypeOp::Cast, written_read, v_ty));
        ir.written_casts.insert(written_cast);
        let written_ret = ir.add_expr(IrExpr::Return(Some(written_cast)));
        ir.add_fun(IrFunction {
            name: "writtenCastToV".into(),
            params: vec![any_ty],
            ret: any_ty,
            body: Some(written_ret),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        let run = EmitRun::default();
        let classes = emit_for_test(&ir, "demo/FacadeKt", &run)
            .unwrap_or_else(|| panic!("emission bailed: {:?}", run.inline_bail()));
        let facade_bytes = &classes
            .iter()
            .find(|(name, _)| name == "demo/FacadeKt")
            .expect("demo/FacadeKt facade emitted")
            .1;

        for (method, desc) in [
            ("retAny", "(Ljava/lang/Object;)Ljava/lang/Object;"),
            ("retNullableAny", "(Ljava/lang/Object;)Ljava/lang/Object;"),
            ("localAny", "(Ljava/lang/Object;)Ljava/lang/Object;"),
            ("assignAny", "(Ljava/lang/Object;)Ljava/lang/Object;"),
            ("fieldAny", "(Ljava/lang/Object;Ldemo/Holder;)V"),
        ] {
            let code = read_method_code(facade_bytes, method, desc)
                .unwrap_or_else(|| panic!("{method} missing"));
            assert!(
                !code.code.contains(&0xc0),
                "{method} must emit no checkcast for Any slot: {:?}",
                code.code
            );
        }

        let ret_super = read_method_code(facade_bytes, "retSuper", "(Ljava/lang/Object;)Ldemo/I;")
            .expect("retSuper missing");
        let super_casts = ret_super.code.iter().filter(|&&op| op == 0xc0).count();
        assert_eq!(
            super_casts, 1,
            "retSuper must cast once directly to interface I: {:?}",
            ret_super.code
        );

        let written = read_method_code(
            facade_bytes,
            "writtenCastToV",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
        )
        .expect("writtenCastToV missing");
        assert!(
            written.code.contains(&0xc0),
            "written `as V` cast must keep its checkcast: {:?}",
            written.code
        );
    }
}
