//! Declarations of, and calls to, an override whose primitive result the JVM declares as its
//! wrapper.
//!
//! [`crate::override_results`] chooses the wrapper as such an override's JVM result; common IR
//! keeps the Kotlin result. The declaration names the wrapper in its descriptor and `Signature` and
//! boxes what it returns. A call names the wrapper in its descriptor and, where the value is used,
//! reads the primitive out of it, as kotlinc's codegen coerces a call's physical result to the type
//! its consumer wants; a reference consumer takes the wrapper as it is, and a discarded call pops it.

use super::inline_call::parse_descriptor_params;
use super::scalar_coercion::{box_prim_free, unbox_prim_from};
use super::signature_formatter::{JvmSignatureFormatter, MethodSignatureParts};
use super::{
    discard, ir_method_desc, ir_ty_to_jvm, jvm_declared_ty, jvm_is_erased_top, method_descriptor,
    method_signature, ty_from_descriptor_ret, type_descriptor, CodeBuilder, EmitEnv, Emitter,
};
use crate::collection_override_signatures::OverrideSignature;
use crate::override_results::OverrideResults;
use krusty::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::types::Ty;

const NOT_NULL: &str = "Lorg/jetbrains/annotations/NotNull;";
const NULLABLE: &str = "Lorg/jetbrains/annotations/Nullable;";

/// The physical JVM parameter types of a placed method (a `-jvm-default=disable` holder for a
/// boxed `MutableCollection.remove` override unboxes parameter 0 back to `int`).
pub(super) fn placed_method_params(
    ir: &IrFile,
    env: &EmitEnv<'_>,
    function: u32,
    is_holder: bool,
) -> Vec<Ty> {
    let mut params = super::declaration_types::jvm_function_params(ir, function);
    if is_holder
        && env
            .override_results
            .collection_boxed_parameters
            .is_disabled_interface_holder(function)
        && !params.is_empty()
    {
        if let Some(semantic) = env
            .override_results
            .collection_boxed_parameters
            .semantic_parameter(function)
        {
            params[0] = crate::collection_boxed_parameters::unboxed_jvm_carrier(ir, semantic);
        }
    }
    params
}

/// The declaration annotation for a result after the boxed-override representation is selected.
///
/// Common IR keeps the non-null primitive Kotlin result, which ordinarily has no JVM nullability
/// annotation. When [`OverrideResults`] gives that declaration a wrapper result, the wrapper is a
/// non-null reference at the class-file boundary and kotlinc publishes `@NotNull` on it.
///
/// A parameter that a collection method-entry guard covers accepts `null` at the class-file
/// boundary (the guard answers it with the neutral result), so kotlinc publishes `@Nullable` on it.
pub(super) fn declared_nullability(
    ir: &IrFile,
    env: &EmitEnv<'_>,
    function: u32,
) -> super::declared_nullability::DeclaredNullability {
    placed_declared_nullability(ir, env, function, false)
}

pub(super) fn placed_declared_nullability(
    ir: &IrFile,
    env: &EmitEnv<'_>,
    function: u32,
    is_holder: bool,
) -> super::declared_nullability::DeclaredNullability {
    let mut declared = super::declared_nullability::declared_nullability(ir, function);
    if env.override_results.boxes(function) {
        declared.result = Some(NOT_NULL);
    }
    if let Some(plan) = env.collection_method_entry_barriers.plan(function) {
        for checked in &plan.parameters {
            if let Some(annotation) = declared.parameters.get_mut(checked.parameter) {
                *annotation = Some(NULLABLE);
            }
        }
    }
    if let Some(parameter) = env
        .override_results
        .collection_boxed_parameters
        .physical_parameter_index(ir, function)
    {
        if let Some(annotation) = declared.parameters.get_mut(parameter) {
            *annotation = (!(is_holder
                && env
                    .override_results
                    .collection_boxed_parameters
                    .is_disabled_interface_holder(function)))
            .then_some(NULLABLE);
        }
    }
    declared
}

impl Emitter<'_> {
    /// Allocate parameter slots for `fid` and mark any `Int`/`UInt` parameter boxed for
    /// `MutableCollection.remove` so scalar uses unbox while reference consumers forward the box.
    pub(super) fn enter_function_parameters(
        &mut self,
        fid: u32,
        param_tys: &[Ty],
        receiver_value: bool,
        is_holder: bool,
    ) {
        for (i, t) in param_tys.iter().enumerate() {
            let vi = i as u32 + u32::from(receiver_value);
            let slot = self.frame.enter(super::frame_map::FrameKey::Value(vi), *t);
            self.slots.insert(vi, (slot, *t));
        }
        if is_holder
            && self
                .override_results
                .collection_boxed_parameters
                .is_disabled_interface_holder(fid)
        {
            return;
        }
        if let Some((vi, scalar)) = self
            .override_results
            .collection_boxed_parameters
            .boxed_scalar_parameter(self.ir, fid, receiver_value)
        {
            self.boxed_scalar_values.insert(vi, scalar);
        }
    }
    /// The primitive Kotlin result of call `e`, when its callee's JVM result is the wrapper.
    pub(super) fn boxed_call_result(&self, e: ExprId) -> Option<Ty> {
        self.override_results.boxed_call_result(self.ir, e)
    }

    /// The JVM result call `e` reads: the wrapper its callee is declared with, or `result`.
    pub(super) fn physical_call_result(&self, e: ExprId, result: Ty) -> Ty {
        match self.boxed_call_result(e) {
            Some(primitive) => jvm_declared_ty(&Ty::nullable(primitive)),
            None => result,
        }
    }

    /// `descriptor` of call `e`, naming the wrapper result its callee is declared with.
    pub(super) fn physical_call_descriptor(&self, e: ExprId, descriptor: &str) -> String {
        if self.polymorphic_results.invokes_void(e) {
            let parameters = parse_descriptor_params(descriptor)
                .unwrap_or_else(|| panic!("a call descriptor is valid: {descriptor}"));
            return method_descriptor(&parameters, Ty::Unit);
        }
        let Some(primitive) = self.boxed_call_result(e) else {
            return descriptor.to_string();
        };
        let parameters = parse_descriptor_params(descriptor)
            .unwrap_or_else(|| panic!("a call descriptor is valid: {descriptor}"));
        method_descriptor(&parameters, jvm_declared_ty(&Ty::nullable(primitive)))
    }

    /// Emit `node`, the expression `e`, leaving the value of its Kotlin type: a call whose callee
    /// returns the wrapper of its primitive result is unboxed.
    pub(super) fn emit_value_node(&mut self, e: ExprId, node: &IrExpr, code: &mut CodeBuilder) {
        if self.polymorphic_results.needs_unit_value(e) {
            self.with_void_polymorphic_result(e, |emitter| {
                emitter.emit_physical_value_node(e, node, code);
            });
            self.coerce_reference_on_stack(Ty::Unit, Ty::obj("kotlin/Unit"), code);
            return;
        }
        if let Some(primitive) = self.boxed_call_result(e) {
            let inserted = self.erased_results.insert(e);
            self.emit_physical_value_node(e, node, code);
            if inserted {
                self.erased_results.remove(&e);
            }
            let wrapper = jvm_declared_ty(&Ty::nullable(primitive));
            let on_stack = self
                .ir
                .jvm_overridden_call_realizations
                .get(&e)
                .map(|realization| ty_from_descriptor_ret(&realization.descriptor))
                .filter(|ty| ty.is_reference())
                .unwrap_or(wrapper);
            unbox_prim_from(self.cw, code, on_stack, primitive);
        } else {
            self.emit_physical_value_node(e, node, code);
        }
    }

    /// Emit `node`, the discarded expression `e`, when it is a call whose callee returns the
    /// wrapper of its primitive result: kotlinc pops the wrapper without unboxing it. `false`,
    /// having emitted nothing, for anything else.
    pub(super) fn emit_discarded_boxed_call(
        &mut self,
        e: ExprId,
        node: &IrExpr,
        code: &mut CodeBuilder,
    ) -> bool {
        let Some(primitive) = self.boxed_call_result(e) else {
            return false;
        };
        let inserted = self.erased_results.insert(e);
        self.emit_physical_value_node(e, node, code);
        if inserted {
            self.erased_results.remove(&e);
        }
        discard(jvm_declared_ty(&Ty::nullable(primitive)), code);
        true
    }

    /// The compiled `suspend inline` call `value` reads, under implicit coercions, when its
    /// spliced bytecode already leaves a JVM `Object` result: a primitive result is not one, it is
    /// boxed by the return.
    fn erased_suspend_inline_call(&self, mut value: ExprId) -> Option<ExprId> {
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.ir.expr(value)
        {
            value = *arg;
        }
        self.ir
            .compiled_inline_call(value)
            .filter(|function| self.ir.suspend_funs.contains(function))
            .filter(|_| !self.value_ty(value).is_jvm_scalar())
            .map(|_| value)
    }

    /// Emit `value` as the result of the function being emitted, declared on the JVM to return
    /// `ret`. Common IR returns the Kotlin result; an override whose primitive result the JVM
    /// declares as its wrapper boxes it here, once, as kotlinc's body does.
    pub(super) fn emit_returned_value(&mut self, value: ExprId, ret: Ty, code: &mut CodeBuilder) {
        // The completion is already the physical return's default: nothing to coerce.
        if matches!(self.ir.expr(value), IrExpr::NoResult) {
            self.emit_value(value, code);
            return;
        }
        // A suspend function returns its callee's `Object` as it is: the copied frame of a
        // suspend inline call that is the returned value narrows nothing.
        if ret == Ty::obj("java/lang/Object") {
            if let Some(body) = self.erased_copied_body(value) {
                self.erased_results.insert(body);
                self.emit_value(value, code);
                self.erased_results.remove(&body);
                return;
            }
        }
        if ret == Ty::obj("java/lang/Object") {
            if let Some(call) = self.erased_suspend_inline_call(value) {
                self.emit_value(call, code);
                return;
            }
        }
        // A smart cast to a primitive returned at a reference is the box it tested.
        if let Some(boxed) = self
            .smart_cast_box_read(value)
            .filter(|_| !ir_ty_to_jvm(&ret).is_jvm_scalar())
        {
            let source = self.emit_consumed_operand(boxed, code);
            self.adapt_physical_operand_for(value, source, ret, code);
            return;
        }
        let returned = self.value_ty(value);
        if returned.is_jvm_scalar()
            && !returned.is_unsigned()
            && ret == jvm_declared_ty(&Ty::nullable(returned))
        {
            if self.emit_boxed_boundary_return(value, returned, ret, code) {
                return;
            }
            // The value is already the wrapper this return declares. Unboxing it to box it again
            // is the identity pair; a primitive consumer of the same value still unboxes.
            if self.emit_retained_wrapper(value, code).is_some()
                || self.emit_retained_array_element(value, code).is_some()
                || self.emit_erased_invocation_wrapper(value, returned, ret, code)
            {
                return;
            }
            self.emit_value(value, code);
            box_prim_free(self.cw, code, returned);
        } else if let Some(primitive) = ret
            .non_null()
            .unboxed_primitive()
            .filter(|_| ret == returned)
        {
            if !self.emit_erased_invocation_wrapper(value, primitive, ret, code) {
                self.emit_value_as(value, ret, code);
            }
        } else if let Some(declared) = self.suspend_declared_reference_result(ret, value) {
            // A suspend function returns an erased `Object`, which asks for no cast: the
            // conditional's branches are cast to the type the function declares, as kotlinc casts
            // them to the type it gave the conditional.
            self.emit_value_distributing(self.suspend_result_conditional(value), declared, code);
        } else {
            self.emit_value_as(value, ret, code);
        }
    }

    /// The reference type a suspend function declares for its result, when `value` is a
    /// conditional whose branches convert to it where the return's erased `Object` asks for none.
    fn suspend_declared_reference_result(&self, ret: Ty, value: ExprId) -> Option<Ty> {
        if !crate::ir_emit::declaration_types::jvm_is_erased_top(ir_ty_to_jvm(&ret)) {
            return None;
        }
        let function = self.function?;
        let (_, declared) = self.ir.suspend_declared_sigs.get(&function)?;
        if self.is_value_class_ty(declared) {
            return None;
        }
        let target = ir_ty_to_jvm(declared);
        (!crate::ir_emit::declaration_types::jvm_is_erased_top(target)
            && self
                .conditional_distributing_to(self.suspend_result_conditional(value), target)
                .is_some())
        .then_some(*declared)
    }

    /// The value a suspend return hands to the erased `Object` result: the coercion to the
    /// erased top is what the physical return writes, not a step of the value itself.
    fn suspend_result_conditional(&self, value: ExprId) -> ExprId {
        let mut value = value;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(value)
        {
            if !crate::ir_emit::declaration_types::jvm_is_erased_top(ir_ty_to_jvm(type_operand)) {
                break;
            }
            value = *arg;
        }
        value
    }

    /// Return a function value's invocation as the wrapper this return declares. `invoke` already
    /// produces an erased reference of that wrapper's value; kotlinc narrows it to the wrapper
    /// instead of unboxing it to box it again.
    fn emit_erased_invocation_wrapper(
        &mut self,
        value: ExprId,
        primitive: Ty,
        wrapper: Ty,
        code: &mut CodeBuilder,
    ) -> bool {
        let mut value = value;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(value)
        {
            if type_operand.non_null() != primitive.non_null() {
                return false;
            }
            value = *arg;
        }
        let IrExpr::InvokeFunction { ret, .. } = self.ir.expr(value) else {
            return false;
        };
        if ret.non_null() != primitive
            || self.transformed_result(value).is_some()
            || self.machine_suspensions.contains_key(&value)
            || self.erased_results.contains(&value)
        {
            return false;
        }
        self.erased_results.insert(value);
        self.emit_value(value, code);
        self.erased_results.remove(&value);
        let class = self
            .cw
            .class_ref(&krusty::jvm::names::instanceof_internal_name(wrapper));
        code.checkcast(class);
        true
    }

    /// Return the reference slot under a checked declaration-result coercion directly from a
    /// boxed-result override. A generic delegate may produce `Object`, so narrow it to the wrapper;
    /// a dependency override already produces that wrapper and needs no unbox/box round trip.
    fn emit_boxed_boundary_return(
        &mut self,
        value: ExprId,
        primitive: Ty,
        wrapper: Ty,
        code: &mut CodeBuilder,
    ) -> bool {
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(value)
        else {
            return false;
        };
        if type_operand.non_null() != primitive.non_null() {
            return false;
        }
        let arg = *arg;
        let Some(physical) = self.ir.physical_type(arg) else {
            return false;
        };
        let physical_jvm = ir_ty_to_jvm(&physical);
        let wrapper_jvm = ir_ty_to_jvm(&wrapper);
        if !physical_jvm.is_reference()
            || (physical_jvm != wrapper_jvm && !jvm_is_erased_top(physical_jvm))
        {
            return false;
        }
        self.emit_value(arg, code);
        self.narrow_on_stack(physical, wrapper, code);
        true
    }

    /// Emit `expression` as the wrapper a reference slot wants when a coercion would otherwise
    /// unbox that wrapper and the slot would box a new one. `None`, having emitted nothing, when
    /// `expression` is not such a value.
    pub(super) fn emit_retained_wrapper(
        &mut self,
        expression: ExprId,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        let (producer, wrapper) = self.retained_wrapper_producer(expression)?;
        if self.emit_boxed_call_reference(producer, code).is_some() {
            return Some(wrapper);
        }
        let node = self.ir.expr(producer).clone();
        self.mark_expression_start(producer, code);
        self.emit_physical_value_node(producer, &node, code);
        Some(wrapper)
    }

    /// The call whose JVM result is already a primitive wrapper, under coercions that keep
    /// that carrier or unbox it to the corresponding primitive. Explicit checks are preserved.
    pub(super) fn retained_wrapper_producer(&self, mut expression: ExprId) -> Option<(ExprId, Ty)> {
        let mut targets = [Ty::Error; 4];
        let mut peeled = 0usize;
        let (producer, wrapper) = loop {
            if let Some(wrapper) = self.wrapper_call_result(expression) {
                break (expression, wrapper);
            }
            match self.ir.expr(expression) {
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } => {
                    if peeled == targets.len() {
                        return None;
                    }
                    targets[peeled] = *type_operand;
                    peeled += 1;
                    expression = *arg;
                }
                IrExpr::Block {
                    stmts,
                    value: Some(inner),
                } if stmts.is_empty() => expression = *inner,
                _ => return None,
            }
        };
        let wrapper_jvm = ir_ty_to_jvm(&wrapper).non_null();
        let primitive = wrapper.non_null().unboxed_primitive()?;
        targets[..peeled]
            .iter()
            .all(|target| {
                let carrier = ir_ty_to_jvm(target).non_null();
                carrier == primitive || carrier == wrapper_jvm
            })
            .then_some((producer, wrapper))
    }

    /// The wrapper call `expression` already returns, when `expression` is that call.
    fn wrapper_call_result(&self, expression: ExprId) -> Option<Ty> {
        if !matches!(
            self.ir.expr(expression),
            IrExpr::Call { .. } | IrExpr::MethodCall { .. }
        ) {
            return None;
        }
        if let Some(primitive) = self.boxed_call_result(expression) {
            return Some(jvm_declared_ty(&Ty::nullable(primitive)));
        }
        let physical = self
            .ir
            .physical_type(expression)
            .map(|ty| ir_ty_to_jvm(&ty))?;
        physical
            .non_null()
            .unboxed_primitive()
            .is_some()
            .then_some(physical)
    }

    /// Emit `e` for a consumer that takes a reference, when it is a call whose callee returns the
    /// wrapper of its primitive result: the wrapper is the reference, so nothing unboxes it only to
    /// box it again. The wrapper's type, or `None`, having emitted nothing, for anything else.
    pub(super) fn emit_boxed_call_reference(
        &mut self,
        e: ExprId,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        let primitive = self.boxed_call_result(e)?;
        let node = self.ir.expr(e).clone();
        self.mark_expression_start(e, code);
        self.emit_physical_value_node(e, &node, code);
        Some(jvm_declared_ty(&Ty::nullable(primitive)))
    }
}

/// The descriptor the method declared for `function` has: its result is the wrapper where
/// `override_results` boxes it.
pub(super) fn declared_method_desc(
    ir: &IrFile,
    override_results: &OverrideResults,
    function: u32,
) -> String {
    ir_method_desc(
        &ir.functions[function as usize].params,
        &override_results.physical_result(ir, function),
    )
}

/// The generic `Signature` of the method declared for `function`, when it needs one: its result is
/// the wrapper where `override_results` boxes it. A boxed result is a primitive, so the signature
/// spells it exactly as the descriptor does.
pub(super) fn declared_method_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    override_results: &OverrideResults,
    function: u32,
) -> Option<String> {
    placed_declared_method_signature(formatter, ir, override_results, function, false)
}

pub(super) fn placed_method_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    env: &EmitEnv<'_>,
    fid: u32,
    holder_receiver: Option<krusty::types::TypeName>,
    descriptor: &str,
    ret: Ty,
) -> Option<String> {
    let synthesized = crate::lambda_classes::erases_adapter_signature(ir, fid);
    let method_sig = (!ir.serialization_cache_methods.contains(&fid)
        && !ir.is_lambda_literal(fid)
        && !synthesized)
        .then(|| {
            placed_declared_method_signature(
                formatter,
                ir,
                env.override_results,
                fid,
                holder_receiver.is_some(),
            )
        })
        .flatten();
    match holder_receiver {
        Some(receiver) => super::default_impls::holder_method_signature(
            formatter,
            ir,
            receiver,
            method_sig.as_deref(),
            descriptor,
        ),
        None => match ir.jvm_suspend_impl_bodies.get(&fid).copied() {
            Some((receiver, _)) => super::default_impls::holder_method_signature(
                formatter,
                ir,
                receiver,
                method_sig.as_deref(),
                &method_descriptor(
                    ir.functions[fid as usize]
                        .params
                        .get(1..)
                        .unwrap_or_default(),
                    ret,
                ),
            ),
            None => method_sig,
        },
    }
}

/// The generic `Signature` retention policy for a placed method `fid`.
pub(super) fn placed_method_signature_keeping(
    ir: &IrFile,
    env: &EmitEnv<'_>,
    fid: u32,
) -> super::method_signatures::SignatureKeeping {
    super::method_signatures::SignatureKeeping {
        when_synthetic: super::method_signatures::keeps_signature_when_synthetic(ir, fid),
        descriptor_spelling: super::method_signatures::keeps_signature_spelling_descriptor(ir, fid)
            || env
                .override_results
                .collection_signatures
                .erases_checked_parameters(fid),
    }
}

pub(super) fn placed_declared_method_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    override_results: &OverrideResults,
    function: u32,
    is_holder: bool,
) -> Option<String> {
    // A value class's static replacement (`addAll-impl`) overrides nothing: kotlinc signs it as
    // any member, its moved receiver first, and the policy shapes only the override it backs. A
    // `$DefaultImpls` holder's static overrides nothing either.
    let policy = override_results
        .collection_signatures
        .policy(function)
        .filter(|_| !is_holder && !ir.jvm_value_class_receiver_impls.contains(&function));
    if let Some(policy) = policy {
        return collection_override_signature(formatter, ir, override_results, function, policy);
    }
    declared_types_signature(formatter, ir, override_results, function, is_holder)
}

/// The signature of `function`'s own declared types, which a static that only forwards to the
/// member writes: it overrides nothing, so no collection declaration's policy shapes it.
pub(super) fn declared_types_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    override_results: &OverrideResults,
    function: u32,
    is_holder: bool,
) -> Option<String> {
    let declaration = &ir.functions[function as usize];
    // The unboxed shape decides whether a signature is needed at all; boxing a primitive result
    // never adds generic structure.
    method_signature(formatter, ir, function, declaration)?;
    declared_method_signature_parts_for_slot(formatter, ir, override_results, function, is_holder)
        .map(|parts| parts.render())
        .filter(|signature| {
            is_holder || *signature != declared_method_desc(ir, override_results, function)
        })
}

/// [`declared_method_signature`]'s shape in its grammar's parts, before any comparison with a
/// descriptor: the result element is the wrapper where `override_results` boxes it.
pub(super) fn declared_method_signature_parts(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    override_results: &OverrideResults,
    function: u32,
) -> Option<MethodSignatureParts> {
    declared_method_signature_parts_for_slot(formatter, ir, override_results, function, false)
}

fn declared_method_signature_parts_for_slot(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    override_results: &OverrideResults,
    function: u32,
    is_holder: bool,
) -> Option<MethodSignatureParts> {
    let declaration = &ir.functions[function as usize];
    let mut parts =
        super::method_signatures::method_signature_parts(formatter, ir, function, declaration)?;
    if override_results.boxes(function) {
        assert_eq!(
            parts.result,
            type_descriptor(jvm_declared_ty(&declaration.ret)),
            "a boxed override result is signed as its primitive"
        );
        parts.result = type_descriptor(jvm_declared_ty(&Ty::nullable(declaration.ret)));
    }
    if let Some(index) = override_results
        .collection_boxed_parameters
        .physical_parameter_index(ir, function)
    {
        if is_holder
            && override_results
                .collection_boxed_parameters
                .is_disabled_interface_holder(function)
        {
            if let Some(parameter) = parts.parameters.get_mut(index) {
                *parameter = "I".to_string();
            }
        } else if let Some(semantic) = override_results
            .collection_boxed_parameters
            .semantic_parameter(function)
        {
            if let Some(parameter) = parts.parameters.get_mut(index) {
                *parameter = type_descriptor(jvm_declared_ty(&Ty::nullable(semantic)));
            }
        }
    }
    Some(parts)
}

/// kotlinc's signature for an override of a collection declaration with a signature policy: the
/// declaration's collection parameter star-projected, every declaration-site variance of the
/// parameters written, or a type-safe declaration's checked parameters as `Object`.
fn collection_override_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    override_results: &OverrideResults,
    function: u32,
    policy: OverrideSignature,
) -> Option<String> {
    let declaration = &ir.functions[function as usize];
    let (parameters, mut result) = semantic_signature(ir, function);
    // The signature and the descriptor name the wrapper where the method returns it.
    let mut physical = declaration.ret;
    if override_results.boxes(function) {
        result = Ty::nullable(result);
        physical = Ty::nullable(physical);
    }
    written_signature(
        formatter,
        parameters,
        result,
        policy,
        &ir_method_desc(&declaration.params, &physical),
    )
}

/// The signature policy's shape for the interface entry a value class writes on its box for the
/// static replacement `member`, when `member` backs an override with a policy. The entry is that
/// override: its parameters are the replacement's less its leading carrier. The outer `None` is a
/// member without a policy; the inner one a policy that writes no signature beyond `descriptor`.
pub(super) fn value_class_entry_collection_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    override_results: &OverrideResults,
    member: u32,
    descriptor: &str,
) -> Option<Option<String>> {
    let policy = override_results.collection_signatures.policy(member)?;
    // The member's semantic signature is the override's own; its lowered parameters lead with the
    // carrier.
    let (parameters, result) = ir
        .member_semantic_sigs
        .get(&member)
        .cloned()
        .unwrap_or_else(|| {
            let declaration = &ir.functions[member as usize];
            assert!(
                !declaration.params.is_empty(),
                "a lowered value-class member takes its carrier ahead of the entry's parameters"
            );
            (declaration.params[1..].to_vec(), declaration.ret)
        });
    Some(written_signature(
        formatter, parameters, result, policy, descriptor,
    ))
}

/// The `Signature` a policy override writes beside `descriptor`. kotlinc signs an override whose
/// checked parameters it erases whenever the declared types needed a signature, even where the
/// erased one spells the descriptor, unless the method returns a scalar.
fn written_signature(
    formatter: &JvmSignatureFormatter<'_>,
    parameters: Vec<Ty>,
    result: Ty,
    policy: OverrideSignature,
    descriptor: &str,
) -> Option<String> {
    let needed = match policy {
        OverrideSignature::ErasedCheckedParameters(_) => {
            !jvm_declared_ty(&result).is_jvm_scalar()
                && formatter
                    .method_positions(&parameters, &result)
                    .is_some_and(|declared| declared != descriptor)
        }
        OverrideSignature::Policy(_) => false,
    };
    policy_signature(formatter, parameters, result, policy)
        .filter(|signature| needed || signature != descriptor)
}

/// `function`'s semantic parameters and result.
fn semantic_signature(ir: &IrFile, function: u32) -> (Vec<Ty>, Ty) {
    let declaration = &ir.functions[function as usize];
    ir.member_semantic_sigs
        .get(&function)
        .cloned()
        .unwrap_or_else(|| (declaration.params.clone(), declaration.ret))
}

/// `policy` applied to an override's `parameters` and `result`.
fn policy_signature(
    formatter: &JvmSignatureFormatter<'_>,
    mut parameters: Vec<Ty>,
    result: Ty,
    policy: OverrideSignature,
) -> Option<String> {
    policy.shape_parameters(&mut parameters, true);
    if policy.writes_declaration_site_wildcards() {
        formatter.method_positions_with_declaration_site_wildcards(&parameters, &result)
    } else {
        formatter.method_positions(&parameters, &result)
    }
}
