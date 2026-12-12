//! A function value's invocation: `FunctionN.invoke` returns erased `Object`, which the consumer
//! materializes at the type it needs. A consumer that takes the erased slot as it is (see
//! `emit_consumed_operand`) skips the narrowing to the function's declared result.

use super::*;
use krusty::types::TyKind;

pub(super) fn is_high_arity_function(arity: u8) -> bool {
    krusty::jvm::names::uses_function_n(usize::from(arity))
}

pub(super) fn jvm_function_interface(arity: u8) -> String {
    krusty::jvm::names::function_interface_internal_name(usize::from(arity))
}

/// `FunctionN.invoke`'s erased descriptor: one `Object` per parameter, or the array of them.
pub(super) fn jvm_function_invoke_descriptor(arity: u8) -> String {
    let parameters = if is_high_arity_function(arity) {
        "[Ljava/lang/Object;".to_string()
    } else {
        "Ljava/lang/Object;".repeat(usize::from(arity))
    };
    format!("({parameters})Ljava/lang/Object;")
}

fn kproperty_interface(arity: u8, mutable: bool) -> Option<&'static str> {
    match (arity, mutable) {
        (0, false) => Some("kotlin/reflect/KProperty0"),
        (0, true) => Some("kotlin/reflect/KMutableProperty0"),
        (1, false) => Some("kotlin/reflect/KProperty1"),
        (1, true) => Some("kotlin/reflect/KMutableProperty1"),
        (2, false) => Some("kotlin/reflect/KProperty2"),
        (2, true) => Some("kotlin/reflect/KMutableProperty2"),
        _ => None,
    }
}

fn kproperty_interface_for_name(
    arity: u8,
    internal: krusty::types::TypeName,
) -> Option<&'static str> {
    for mutable in [false, true] {
        if let Some(iface) = kproperty_interface(arity, mutable) {
            if internal == krusty::types::type_name(iface) {
                return Some(iface);
            }
        }
    }
    None
}

impl Emitter<'_> {
    /// Push the function value and its boxed arguments, then call `invoke`, leaving its erased
    /// `Object` result.
    pub(super) fn emit_function_invocation(
        &mut self,
        e: u32,
        func: u32,
        args: &[u32],
        params: &[Ty],
        code: &mut CodeBuilder,
    ) {
        // Every argument crosses `invoke` as the `Object` it is; an inlined literal's body
        // materializes it at its own parameter.
        let args = &self.slot_operands(args, super::operand_stack::KeptSmartCasts::None);
        if let IrExpr::GetValue(value) = self.ir.expr(func) {
            if let Some(alias) = self.inline_lambda_alias(*value) {
                self.emit_aliased_invocation(&alias, args, params, code);
                return;
            }
        }
        // `invoke`'s erased `Object` slot reads a smart-cast primitive as the box it already is.
        let args = &args
            .iter()
            .map(|&arg| self.smart_cast_box(arg).unwrap_or(arg))
            .collect::<Vec<_>>();
        let n = args.len();
        let high_arity = is_high_arity_function(n as u8);
        let iface = self.invocation_interface(func, n as u8);
        let argument_array_type = Ty::array(Ty::nullable(Ty::obj("kotlin/Any")));
        if args.iter().any(|&a| self.spills_operand_prefix(a)) {
            // An argument that cannot carry the operand stack can't run with the function value
            // on it. Evaluate the function + args into temps first (in order), then load and box.
            self.emit_value(func, code);
            let receiver_type = self.value_ty(func);
            let mut temps = vec![self.spill_operand(func, receiver_type, code)];
            for &arg in args {
                let ty = self.emit_function_argument(arg, code);
                temps.push(self.spill_operand(arg, ty, code));
            }
            load(temps[0].1, temps[0].0, code);
            self.cast_receiver_to_invocation_interface(func, &iface, code);
            let argument_array = if high_arity {
                code.push_int(n as i32, self.cw);
                let object = self.cw.class_ref("java/lang/Object");
                code.anewarray(object);
                let temporary = self
                    .frame
                    .enter_temp(frame_map::TempRole::FunctionArguments, argument_array_type);
                let slot = temporary.slot();
                store(argument_array_type, slot, code);
                Some((
                    slot,
                    self.lease_frame_temporary(temporary, argument_array_type),
                ))
            } else {
                None
            };
            for (i, &(slot, t, _)) in temps[1..].iter().enumerate() {
                if let Some((array, _)) = argument_array {
                    load(argument_array_type, array, code);
                    code.push_int(i as i32, self.cw);
                }
                load(t, slot, code);
                let semantic = params.get(i).copied().unwrap_or(t);
                box_prim_free(self.cw, code, semantic_scalar_adapter(semantic, t));
                if high_arity {
                    code.array_store(0x53, 1); // aastore
                }
            }
            if let Some((slot, lease)) = argument_array {
                load(argument_array_type, slot, code);
                self.release_temporary(lease);
            }
            self.release_operand_spills(&temps);
        } else {
            self.emit_value(func, code);
            self.cast_receiver_to_invocation_interface(func, &iface, code);
            let argument_array = if high_arity {
                code.push_int(n as i32, self.cw);
                let object = self.cw.class_ref("java/lang/Object");
                code.anewarray(object);
                let temporary = self
                    .frame
                    .enter_temp(frame_map::TempRole::FunctionArguments, argument_array_type);
                let slot = temporary.slot();
                store(argument_array_type, slot, code);
                Some((
                    slot,
                    self.lease_frame_temporary(temporary, argument_array_type),
                ))
            } else {
                None
            };
            for (i, &arg) in args.iter().enumerate() {
                if let Some((array, _)) = argument_array {
                    load(argument_array_type, array, code);
                    code.push_int(i as i32, self.cw);
                }
                let at = self.emit_function_argument(arg, code);
                let semantic = params.get(i).copied().unwrap_or(at);
                // `FunctionN` parameters are erased `Object`, but wrapper selection is a
                // semantic operation. Retaining `params` on the IR node prevents an unsigned
                // argument from being boxed as the signed wrapper of its shared carrier.
                box_prim_free(self.cw, code, semantic_scalar_adapter(semantic, at));
                if high_arity {
                    code.array_store(0x53, 1); // aastore
                }
            }
            if let Some((slot, lease)) = argument_array {
                load(argument_array_type, slot, code);
                self.release_temporary(lease);
            }
        }
        let m =
            self.cw
                .interface_methodref(&iface, "invoke", &jvm_function_invoke_descriptor(n as u8));
        // A function VALUE's invocation is a dispatch like any other: after the operands
        // have each marked their own line, the call's own line returns at the `invoke`.
        // A transformed suspension also takes the markers a direct suspend call takes.
        self.mark_call_start(e, code);
        code.invokeinterface(m, if high_arity { 1 } else { n as i32 }, 1);
    }

    /// A nested invocation can forward its erased reference result straight to an Object slot.
    /// Scalar results still go through their semantic boxing adapter.
    fn emit_function_argument(&mut self, argument: u32, code: &mut CodeBuilder) -> Ty {
        if let Some(erased) =
            self.emit_erased_scalar_box(argument, Ty::obj("java/lang/Object"), code)
        {
            return erased;
        }
        if matches!(self.ir.expr(argument), IrExpr::InvokeFunction { .. })
            && self.value_ty(argument).is_reference()
        {
            return self.emit_consumed_operand(argument, code);
        }
        self.emit_value(argument, code);
        self.value_ty(argument)
    }

    /// The reflection/function interface whose `invoke` this invocation dispatches on.
    fn invocation_interface(&self, func: u32, arity: u8) -> String {
        let semantic = self
            .ir
            .logical_type(func)
            .unwrap_or_else(|| self.value_ty(func));
        if let Some(internal) = semantic.non_null().obj_internal() {
            if let Some(property_interface) = kproperty_interface_for_name(arity, internal) {
                return property_interface.to_string();
            }
        }
        if let Some(internal) = self.value_ty(func).non_null().obj_internal() {
            if let Some(property) = self
                .ir
                .class_id_by_name(internal)
                .and_then(|class| self.ir.classes[class as usize].prop_ref.as_ref())
            {
                if let Some(property_interface) = kproperty_interface(arity, property.mutable) {
                    return property_interface.to_string();
                }
            }
        }
        jvm_function_interface(arity)
    }

    /// `invokeinterface` dispatches on the selected `FunctionN` or `KPropertyN`. A receiver already
    /// realized as that interface is invoked directly; every other realized representation is
    /// `checkcast` to it first.
    fn cast_receiver_to_invocation_interface(
        &mut self,
        func: u32,
        interface: &str,
        code: &mut CodeBuilder,
    ) {
        let interface_identity = krusty::types::type_name(interface);
        let realized = ir_ty_to_jvm(&self.value_ty(func));
        let already_interface = matches!(
            realized.non_null().kind(),
            TyKind::Obj(name, _) if name == interface_identity
        );
        if !already_interface {
            code.checkcast(self.cw.class_ref(interface));
        }
    }

    /// Read an invocation's erased result as the function's declared return type `ret`.
    pub(super) fn narrow_invocation_result(&mut self, ret: Ty, code: &mut CodeBuilder) {
        // The interface returns `Object`; cast/unbox to the function's declared return type.
        // Select a scalar adapter from that semantic return before `ir_ty_to_jvm` reduces an
        // unsigned type to its signed carrier. This is the common consumer for real lambdas,
        // callable references, and property references, independent of which producer object
        // supplied the `FunctionN` implementation.
        let rt = ir_ty_to_jvm(&ret);
        if rt.is_jvm_scalar() {
            unbox_prim_from(
                self.cw,
                code,
                Ty::obj("java/lang/Object"),
                semantic_scalar_adapter(ret, rt),
            );
        } else {
            match rt.kind() {
                TyKind::Unit | TyKind::Nothing => code.pop(),
                TyKind::STRING => {
                    let ci = self.cw.class_ref("java/lang/String");
                    code.checkcast(ci);
                }
                // A value-class result is its box (`kotlin/UByteArray`), which the callable-reference
                // adapter or lambda tail produced. Its carrier (`[B`) is what the box's unbox yields,
                // not what the interface returned.
                _ if self.is_value_class_ty(&ret) => {
                    let box_class = ret
                        .non_null()
                        .obj_internal()
                        .expect("a value class names a class");
                    let ci = self.cw.class_ref(
                        &krusty::jvm::jvm_class_map::to_jvm_classfile_type_name(box_class).render(),
                    );
                    code.checkcast(ci);
                }
                _ if rt.is_array() => {
                    let ci = self.cw.class_ref(&type_descriptor(rt));
                    code.checkcast(ci);
                }
                // `StackValue.coerce` between two equal types writes nothing: an erased result
                // stays the `Object` the interface returned.
                TyKind::Obj(internal, _) if rt != Ty::obj("java/lang/Object") => {
                    let ci = self.cw.class_ref(&internal.render());
                    code.checkcast(ci);
                }
                _ => {}
            }
        }
    }

    /// Emit a generated function-value invocation whose result adaptation belongs outside the
    /// external inline frame that contains it. The exact invocation is marked by common IR; an
    /// unmarked invocation, a transformed suspension, or an intentionally erased result stays on
    /// the ordinary all-at-once path.
    pub(super) fn emit_invocation_before_result_adaptation(
        &mut self,
        expression: u32,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        if self
            .ir
            .invocation_result_adaptation_line(expression)
            .is_none()
            || self.transformed_result(expression).is_some()
            || self.erased_results.contains(&expression)
        {
            return None;
        }
        let IrExpr::InvokeFunction {
            func,
            args,
            params,
            ret,
        } = self.ir.expr(expression).clone()
        else {
            return None;
        };
        self.emit_function_invocation(expression, func, &args, &params, code);
        Some(ret)
    }

    /// Enter the caller again at the physical adaptation of an erased function-value result.
    pub(super) fn finish_function_invocation_result(
        &mut self,
        expression: u32,
        ret: Ty,
        code: &mut CodeBuilder,
    ) {
        // A transformed suspension materializes its declared result when the point closes.
        // Narrowing here would checkcast the erased `Object` first.
        if self.transformed_result(expression).is_some() || self.erased_results.remove(&expression)
        {
            return;
        }
        if self.ir.inline_result_adaptation_restores_early(expression) {
            let line = self
                .ir
                .invocation_result_adaptation_line(expression)
                .expect("a claimed invocation adaptation must retain its caller line");
            // This is the expansion's return to caller-owned code. Reset the callee line before
            // marking it because a source initializer or branch condition restores its line
            // before its store/jump. A return does not claim this boundary: its own instruction
            // restores the caller line after narrowing instead.
            code.forget_line();
            self.mark_expression_line(expression, line, code);
        }
        self.narrow_invocation_result(ret, code);
    }
}
