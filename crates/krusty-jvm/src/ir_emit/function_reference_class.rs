//! The class a callable reference compiles to when it is not an `invokedynamic`: its carrier
//! superclass, constructor, `invoke` dispatch and singleton instance.

use super::*;

/// Emit a synthesized function-reference subclass (`<Owner>$ref$N extends FunctionReferenceImpl
/// implements Function<arity>`): an UNBOUND ref gets a `public static final INSTANCE` + a no-arg ctor
/// `super(arity, owner.class, name, sig, flags)`; a BOUND ref gets a `(Object)` ctor delegating to
/// `super(arity, receiver, owner.class, name, sig, flags)` (the base stores the receiver). The single
/// erased `invoke(Object…)Object` casts/unboxes its args and dispatches to the target, boxing the
/// result (or returning the `Unit` singleton for a `void` target). Reference EQUALITY (`::f == ::f`,
/// `a::m != b::m`) is inherited from `FunctionReferenceImpl` (compares owner/name/signature/receiver).
pub(super) fn emit_func_ref_class(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    facade: &str,
    env: &EmitEnv,
    opts: &EmitOptions,
) -> Vec<u8> {
    use krusty::ir::FrDispatch;
    let fr = c.func_ref.as_ref().unwrap();
    let physical_arity = u8::try_from(fr.param_tys.len())
        .expect("JVM function-reference arity must fit its runtime carrier");
    let bound_receiver = if ir
        .reference
        .has(krusty::kotlin_version::Quirk::BoundFunctionReferenceNumbersReceiver)
    {
        "receiver0"
    } else {
        "receiver"
    };
    // Structural adapters name their exact common-IR target. Derive the physical JVM parameters
    // from that declaration so sparse representation facts (notably shared mutable-capture cells)
    // cannot disagree between the helper descriptor and the reference carrier's invoke call.
    let target_param_tys = fr
        .local_target
        .map(|target| jvm_function_params(ir, target))
        .unwrap_or_else(|| jvm_tys(&fr.target_param_tys));
    let field_capture_count = fr.field_capture_count as usize;
    let field_capture_tys = target_param_tys
        .get(..field_capture_count)
        .expect("callable-reference captures are a prefix of its adapter parameters");
    let field_capture_descs = field_capture_tys
        .iter()
        .map(|capture| type_descriptor(*capture))
        .collect::<Vec<_>>();
    // The constructor's field captures follow the bound contexts, which it takes as one array.
    let stored_contexts = fr.bound_contexts as usize;
    let context_receiver =
        crate::function_references::context_uses_receiver_slot(ir, stored_contexts, fr.bound);
    let context_array = stored_contexts > 0 && !context_receiver;
    let runtime_bound_receiver = fr.bound || context_receiver;
    let ctor_capture_tys = &field_capture_tys[stored_contexts..];
    let ctor_capture_descs = &field_capture_descs[stored_contexts..];
    let capture_signatures = capture_signatures(ir, env, fr);
    // A missing `owner_class`/`call_owner` is the facade sentinel (a top-level function lives on the
    // file facade, whose name isn't known until emit) — resolve it here.
    // An array classifier has no class of its own: its members are reflected on the JVM array
    // class, whose constant is its descriptor (`[I`, or the erased `[Ljava/lang/Object;`).
    let owner_class = fr.owner_class_or_facade(facade);
    let owner_class = krusty::jvm::names::array_class_descriptor(&owner_class)
        .unwrap_or_else(|| krusty::jvm::jvm_class_map::to_jvm_internal(&owner_class).to_string());
    let call_owner_identity = fr.call_owner;
    let call_owner = fr.call_owner_or_facade(facade);
    let call_owner = krusty::jvm::jvm_class_map::to_jvm_internal(&call_owner).to_string();
    let fq = c.fq_name();
    let superclass = if fr.fun_interface_constructor {
        "kotlin/jvm/internal/FunInterfaceConstructorReference".to_string()
    } else if fr.adapted {
        "kotlin/jvm/internal/AdaptedFunctionReference".to_string()
    } else {
        c.superclass()
    };
    // The carrier's generic header: its runtime base class, then the Kotlin function type it
    // implements (and the suspend marker interface), written as a supertype, without wildcards. A
    // function type that reduces to its raw class carries no type arguments to record, so the
    // class has no `Signature`, as in kotlinc.
    let suspend = fr.is_suspend;
    let signature = JvmSignatureFormatter::new(ir, env)
        .ty_at(&fr.function_type, Wildcards::Supertype)
        .filter(|function| function.contains('<'))
        .map(|function| {
            let marker = if suspend {
                "Lkotlin/coroutines/jvm/internal/SuspendFunction;"
            } else {
                ""
            };
            format!("L{superclass};{function}{marker}")
        });
    let mut cw = new_writer_generic(&fq, signature.as_deref(), &superclass, opts);
    if let Some(signature) = &signature {
        cw.set_signature(signature);
    }
    // Package-private, kotlinc's shape — EXCEPT when the class lands cross-package (an
    // INLINE-SPLICED reference regenerates the callee module's adapter under the callee's package
    // while the caller lives elsewhere) or is declared in an inline function's scope, which kotlinc
    // makes public (`inInlineFunctionScope`): the function's callers construct it from any package.
    let cross_package =
        fq.rsplit_once('/').map(|(p, _)| p) != facade.rsplit_once('/').map(|(p, _)| p);
    let inline_reachable = super::enclosure::in_inline_function_scope(ir, c);
    // kotlinc marks every callable-reference carrier ACC_SYNTHETIC.
    let public_class = super::inline_class_is_public(ir, c.enclosure, inline_reachable);
    cw.set_access(if cross_package || public_class {
        0x1000 | 0x0001 | 0x0010 | 0x0020 // SYNTHETIC | PUBLIC | FINAL | SUPER
    } else {
        0x1000 | 0x0010 | 0x0020 // SYNTHETIC | FINAL | SUPER
    });
    // kotlinc's enclosure record: the scope the reference is written in, and an inner-only
    // `InnerClasses` entry for the class itself and each class it names.
    if let Some((owner, method)) = class_enclosure(ir, env.override_results, c, facade) {
        match method {
            Some((name, descriptor)) => cw.set_enclosing_method(&owner, &name, &descriptor),
            None => cw.set_enclosing_class(&owner),
        }
    }
    // A reference the inline function itself declares is mapped like the lambdas it declares: the
    // class carries the function's file as its own source map. One nested in a class or lambda
    // of that function is the outer class's code, already mapped.
    if matches!(c.enclosure, Some(krusty::ir::IrEnclosure::Function(function)) if ir.inline_fns.contains(&function))
    {
        super::enclosure::start_inline_class_source_map(
            ir,
            env.override_results,
            c,
            None,
            facade,
            &mut cw,
        );
    }
    env.inner_classes.register(&mut cw);
    cw.add_interface(&jvm_function_interface(physical_arity));
    if suspend {
        // A suspend reference also carries kotlinc's suspend-function marker interface.
        cw.add_interface("kotlin/coroutines/jvm/internal/SuspendFunction");
    }
    // kotlinc's capture fields are final and synthetic; the dispatching `invoke` keeps its own
    // private ones.
    let capture_access = if fr.invoke.is_some() { 0x1010 } else { 0x0012 };
    let capture_constructor = format!(
        "({}{}{})V",
        ctor_capture_descs.concat(),
        if context_array {
            "[Ljava/lang/Object;"
        } else {
            ""
        },
        if runtime_bound_receiver {
            "Ljava/lang/Object;"
        } else {
            ""
        }
    );
    let capture_constructor_signature =
        capture_signatures.constructor(ctor_capture_descs, context_array, runtime_bound_receiver);
    if !fr.capture_fields.is_empty() {
        // kotlinc visits its constructor first: the fields it fills are interned as its code
        // stores them, and declared after it.
        cw.seed_utf8("<init>");
        cw.seed_utf8(&capture_constructor);
        if let Some(signature) = &capture_constructor_signature {
            cw.seed_utf8(signature);
        }
    }

    // The call argument param types begin AFTER the receiver for an unbound member ref.
    let first_arg = match fr.dispatch {
        FrDispatch::VirtualUnbound => 1usize,
        _ => 0,
    };
    // For `StaticBound` the captured receiver is target arg 0, so invoke arg `k` maps to
    // `target_param_tys[k + 1]`.
    let target_offset =
        field_capture_tys.len() + usize::from(matches!(fr.dispatch, FrDispatch::StaticBound));
    let target_ret_ty = fr
        .local_target
        .map(|target| ir.functions[target as usize].ret)
        .unwrap_or(fr.target_ret_ty);
    let target_ret_jvm = jvm_declared_ty(&target_ret_ty);
    let target_returns_void = matches!(target_ret_ty, Ty::Unit | Ty::Nothing);
    let coerce_unit = fr.ret_ty == Ty::Unit && !target_returns_void;
    let signature = reflected_signature(ir, fr, &target_param_tys, call_owner_identity);

    let call_desc = {
        let mut d = String::from("(");
        for pt in target_param_tys.iter().skip(first_arg) {
            d.push_str(&ir_type_desc(pt));
        }
        d.push(')');
        let ret_desc = if target_returns_void {
            "V".to_string()
        } else {
            type_descriptor(target_ret_jvm)
        };
        d.push_str(&ret_desc);
        d
    };

    if !ctor_capture_tys.is_empty() {
        let descriptor = capture_constructor;
        let capture_words: u16 = ctor_capture_tys.iter().map(|ty| slot_words(*ty)).sum();
        let ctor_locals =
            1 + capture_words + u16::from(context_array) + u16::from(runtime_bound_receiver);
        let mut ctor = CodeBuilder::new(ctor_locals);
        let mut slot = 1u16;
        for (index, ty) in ctor_capture_tys.iter().copied().enumerate() {
            ctor.aload(0);
            load(ty, slot, &mut ctor);
            let field = cw.fieldref(&fq, &fr.capture_fields[index], &ctor_capture_descs[index]);
            ctor.putfield(field, slot_words(ty) as i32 + 1);
            slot += slot_words(ty);
        }
        ctor.aload(0);
        ctor.push_int(physical_arity as i32, &mut cw);
        // The bound context array follows the field captures and precedes the bound receiver,
        // the order of kotlinc's constructor.
        let contexts = context_array;
        if contexts {
            ctor.aload(slot);
            slot += 1;
        }
        if runtime_bound_receiver {
            ctor.aload(slot);
        }
        push_reflection_owner(&mut ctor, &mut cw, fr.owner_class, &owner_class);
        ctor.push_string(&fr.fn_name, &mut cw);
        ctor.push_string(&signature, &mut cw);
        ctor.push_int(fr.flags, &mut cw);
        let super_descriptor = match (contexts, runtime_bound_receiver) {
            (false, true) => {
                "(ILjava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V"
            }
            (false, false) => "(ILjava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V",
            (true, true) => {
                "(I[Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V"
            }
            (true, false) => {
                "(I[Ljava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V"
            }
        };
        let sup = cw.methodref(&superclass, "<init>", super_descriptor);
        ctor.invokespecial(
            sup,
            5 + i32::from(runtime_bound_receiver) + i32::from(contexts),
            0,
        );
        ctor.ret_void();
        for ((name, descriptor), signature) in fr
            .capture_fields
            .iter()
            .zip(ctor_capture_descs)
            .zip(&capture_signatures.fields)
        {
            // The constructor's stores intern the name and descriptor; kotlinc visits the field
            // itself, and so its `Signature`, after every method.
            cw.add_field_late_sig(
                capture_access,
                name,
                descriptor,
                signature.as_deref(),
                None,
                None,
            );
        }
        // kotlinc names a carrier's constructor parameters after the fields they fill.
        let locals = fr.invoke.map(|_| {
            let mut parameters = fr
                .capture_fields
                .iter()
                .map(String::as_str)
                .zip(ctor_capture_descs.iter().map(String::as_str))
                .collect::<Vec<_>>();
            if context_array {
                parameters.push((
                    function_reference_invoke::CONTEXT_ARGUMENTS_PARAMETER_NAME,
                    "[Ljava/lang/Object;",
                ));
            }
            if runtime_bound_receiver {
                parameters.push((bound_receiver, "Ljava/lang/Object;"));
            }
            function_reference_invoke::reference_constructor_locals(&mut cw, &fq, &parameters)
        });
        let signature = capture_constructor_signature.as_deref();
        if cross_package || inline_reachable {
            env.run.finish_code_sig::<0x0001>(
                &mut cw,
                "<init>",
                &descriptor,
                &mut ctor,
                ctor_locals,
                signature,
            );
        } else {
            env.run.finish_code_sig::<0x0000>(
                &mut cw,
                "<init>",
                &descriptor,
                &mut ctor,
                ctor_locals,
                signature,
            );
        }
        if let Some(locals) = locals {
            cw.set_method_debug("<init>", &descriptor, None, &locals);
        }
    } else if context_array {
        // `<init>(Object[] [, Object])V`: super(arity, boundContextArguments [, receiver],
        // owner.class, name, sig, flags). The runtime base class keeps the bound context values.
        let descriptor = if runtime_bound_receiver {
            "([Ljava/lang/Object;Ljava/lang/Object;)V"
        } else {
            "([Ljava/lang/Object;)V"
        };
        let locals_count = 2 + u16::from(runtime_bound_receiver);
        cw.seed_utf8("<init>");
        cw.seed_utf8(descriptor);
        let mut ctor = CodeBuilder::new(locals_count);
        ctor.aload(0);
        ctor.push_int(physical_arity as i32, &mut cw);
        ctor.aload(1);
        if runtime_bound_receiver {
            ctor.aload(2);
        }
        push_reflection_owner(&mut ctor, &mut cw, fr.owner_class, &owner_class);
        ctor.push_string(&fr.fn_name, &mut cw);
        ctor.push_string(&signature, &mut cw);
        ctor.push_int(fr.flags, &mut cw);
        let super_descriptor = if runtime_bound_receiver {
            "(I[Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V"
        } else {
            "(I[Ljava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V"
        };
        let sup = cw.methodref(&superclass, "<init>", super_descriptor);
        ctor.invokespecial(sup, if runtime_bound_receiver { 7 } else { 6 }, 0);
        ctor.ret_void();
        let mut parameters = vec![(
            function_reference_invoke::CONTEXT_ARGUMENTS_PARAMETER_NAME,
            "[Ljava/lang/Object;",
        )];
        if runtime_bound_receiver {
            parameters.push((bound_receiver, "Ljava/lang/Object;"));
        }
        let locals =
            function_reference_invoke::reference_constructor_locals(&mut cw, &fq, &parameters);
        if cross_package || inline_reachable {
            env.run
                .finish_code::<0x0001>(&mut cw, "<init>", descriptor, &mut ctor, locals_count);
        } else {
            env.run
                .finish_code::<0x0000>(&mut cw, "<init>", descriptor, &mut ctor, locals_count);
        }
        cw.set_method_debug("<init>", descriptor, None, &locals);
    } else if runtime_bound_receiver {
        // `<init>(Object)V`: super(arity, receiver, owner.class, name, sig, flags).
        let descriptor = "(Ljava/lang/Object;)V";
        cw.seed_utf8("<init>");
        cw.seed_utf8(descriptor);
        if env.java_parameters {
            cw.seed_utf8(bound_receiver);
        }
        let mut ctor = CodeBuilder::new(2);
        ctor.aload(0);
        ctor.push_int(physical_arity as i32, &mut cw);
        ctor.aload(1);
        push_reflection_owner(&mut ctor, &mut cw, fr.owner_class, &owner_class);
        ctor.push_string(&fr.fn_name, &mut cw);
        ctor.push_string(&signature, &mut cw);
        ctor.push_int(fr.flags, &mut cw);
        let sup = cw.methodref(
            &superclass,
            "<init>",
            "(ILjava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V",
        );
        ctor.invokespecial(sup, 6, 0);
        ctor.ret_void();
        let locals = function_reference_invoke::reference_constructor_locals(
            &mut cw,
            &fq,
            &[(bound_receiver, "Ljava/lang/Object;")],
        );
        // The ctor's access mirrors the class's: a PUBLIC synthetic is constructed from other
        // packages by spliced code.
        if cross_package || inline_reachable {
            env.run
                .finish_code::<0x0001>(&mut cw, "<init>", descriptor, &mut ctor, 2);
        } else {
            env.run
                .finish_code::<0x0000>(&mut cw, "<init>", descriptor, &mut ctor, 2);
        }
        cw.set_method_debug("<init>", descriptor, None, &locals);
        if env.java_parameters {
            cw.set_method_parameters("<init>", descriptor, &[(Some(bound_receiver.into()), 0)]);
        }
    } else if fr.fun_interface_constructor {
        // `<init>()V`: super(interface.class). `FunInterfaceConstructorReference` fixes the arity.
        cw.seed_utf8("<init>");
        cw.seed_utf8("()V");
        let mut ctor = CodeBuilder::new(2);
        ctor.aload(0);
        ctor.ldc_class(&owner_class, &mut cw);
        let sup = cw.methodref(&superclass, "<init>", "(Ljava/lang/Class;)V");
        ctor.invokespecial(sup, 1, 0);
        ctor.ret_void();
        let locals = function_reference_invoke::reference_constructor_locals(&mut cw, &fq, &[]);
        if cross_package || inline_reachable {
            env.run
                .finish_code::<0x0001>(&mut cw, "<init>", "()V", &mut ctor, 2);
        } else {
            env.run
                .finish_code::<0x0000>(&mut cw, "<init>", "()V", &mut ctor, 2);
        }
        cw.set_method_debug("<init>", "()V", None, &locals);
    } else {
        // `<init>()V`: super(arity, owner.class, name, sig, flags).
        cw.seed_utf8("<init>");
        cw.seed_utf8("()V");
        let mut ctor = CodeBuilder::new(1);
        ctor.aload(0);
        ctor.push_int(physical_arity as i32, &mut cw);
        push_reflection_owner(&mut ctor, &mut cw, fr.owner_class, &owner_class);
        ctor.push_string(&fr.fn_name, &mut cw);
        ctor.push_string(&signature, &mut cw);
        ctor.push_int(fr.flags, &mut cw);
        let sup = cw.methodref(
            &superclass,
            "<init>",
            "(ILjava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V",
        );
        ctor.invokespecial(sup, 5, 0);
        ctor.ret_void();
        let locals = function_reference_invoke::reference_constructor_locals(&mut cw, &fq, &[]);
        if cross_package || inline_reachable {
            env.run
                .finish_code::<0x0001>(&mut cw, "<init>", "()V", &mut ctor, 1);
        } else {
            env.run
                .finish_code::<0x0000>(&mut cw, "<init>", "()V", &mut ctor, 1);
        }
        cw.set_method_debug("<init>", "()V", None, &locals);
    }
    // A singleton carrier's `<clinit>` follows its methods, as kotlinc orders them.
    let singleton = field_capture_tys.is_empty() && !fr.bound && fr.bound_contexts == 0;
    if let Some(invoke) = fr.invoke {
        emit_method(
            ir,
            invoke,
            MethodSlot {
                static_owner: StaticOwner::Class(c.fq_name),
                instance: true,
            },
            &fq,
            facade,
            &mut cw,
            env,
        );
        let invoke_bridge = function_reference_invoke::reference_invoke_bridge(fr);
        function_reference_invoke::emit_reference_invoke_bridge(
            ir,
            env.run,
            &mut cw,
            &fq,
            function_reference_invoke::InvokeBridgeTarget {
                bridge: &invoke_bridge,
                suspend: fr.is_suspend,
                invoke,
                arity: physical_arity,
            },
        );
        if singleton {
            emit_singleton_instance_clinit(env.run, &mut cw, &fq);
            add_singleton_instance_field(&mut cw, &fq);
        }
        return super::metadata_policy::finish_reference_class(cw, env, ir, c);
    }

    // Numbered JVM function interfaces stop at arity 22. Larger Kotlin function types use the
    // single `FunctionN.invoke(Object[])Object` carrier; their semantic arity remains unchanged.
    let arity = physical_arity as u16;
    let high_arity = is_high_arity_function(physical_arity);
    let invoke_desc = jvm_function_invoke_descriptor(physical_arity);
    let invoke_locals = if high_arity { 2 } else { 1 + arity };
    let mut inv = CodeBuilder::new(invoke_locals);
    let bound_contexts = fr.bound_contexts as usize;
    for (index, ty) in field_capture_tys.iter().copied().enumerate() {
        inv.aload(0);
        if index < bound_contexts {
            // `(T) this.boundContextArguments[index]`: the runtime base class keeps the values the
            // reference site bound for the declaration's context parameters.
            if context_receiver {
                let receiver = cw.fieldref(&superclass, "receiver", "Ljava/lang/Object;");
                inv.getfield(receiver, 1);
            } else {
                let array =
                    cw.fieldref(&superclass, "boundContextArguments", "[Ljava/lang/Object;");
                inv.getfield(array, 1);
                inv.push_int(index as i32, &mut cw);
                inv.array_load(0x32, 1);
            }
            let declared = jvm_declared_ty(&ty);
            if let Some(unbox) = fr.bound_context_unbox.get(index).copied().flatten() {
                let value_class = unbox.value_class.render();
                let descriptor = format!("(){}", type_descriptor(declared));
                let words = slot_words(declared) as i32;
                property_reference_values::value_class_boundary_conversion(
                    &mut cw,
                    &mut inv,
                    unbox.nullable,
                    |cw, code| {
                        let class = cw.class_ref(&value_class);
                        code.checkcast(class);
                        let method = cw.methodref(&value_class, "unbox-impl", &descriptor);
                        code.invokevirtual(method, 0, words);
                    },
                );
            } else if declared.is_jvm_scalar() {
                unbox_prim_from(&mut cw, &mut inv, Ty::obj("java/lang/Object"), declared);
            } else if let Some(internal) = checkcast_internal(declared) {
                let class = cw.class_ref(&internal);
                inv.checkcast(class);
            }
            continue;
        }
        let field = cw.fieldref(
            &fq,
            &fr.capture_fields[index - bound_contexts],
            &field_capture_descs[index],
        );
        inv.getfield(field, slot_words(ty) as i32);
    }
    // Push the receiver for a member dispatch (`first_arg`, computed above, skips it in the arg loop).
    match fr.dispatch {
        FrDispatch::VirtualBound => {
            inv.aload(0);
            let recv_f = cw.fieldref(&superclass, "receiver", "Ljava/lang/Object;");
            inv.getfield(recv_f, 1);
            let owner_ref = cw.class_ref(&call_owner);
            inv.checkcast(owner_ref);
        }
        FrDispatch::VirtualUnbound => {
            function_reference_invoke::load_erased_function_argument(
                &mut cw, &mut inv, high_arity, 0,
            );
            let owner_ref = cw.class_ref(&call_owner);
            inv.checkcast(owner_ref);
        }
        FrDispatch::Static => {}
        FrDispatch::StaticBound => {
            // The captured receiver is the FIRST static argument: load `this.receiver`, cast to the
            // target receiver type (after any leading ordinary capture fields).
            inv.aload(0);
            let recv_f = cw.fieldref(&superclass, "receiver", "Ljava/lang/Object;");
            inv.getfield(recv_f, 1);
            if let Some(vc) = &fr.staticbound_recv_unbox {
                // A VALUE-CLASS receiver (`Z(42)::ext`) is stored BOXED: `checkcast` to the box class then
                // `unbox-impl` to the underlying the mangled target expects (`Z`→`int`).
                let vc = vc.render();
                let cref = cw.class_ref(&vc);
                inv.checkcast(cref);
                let under = jvm_declared_ty(
                    target_param_tys
                        .get(field_capture_count)
                        .copied()
                        .as_ref()
                        .unwrap_or(&Ty::Error),
                );
                let m = cw.methodref(&vc, "unbox-impl", &format!("(){}", type_descriptor(under)));
                inv.invokevirtual(m, 0, slot_words(under) as i32);
            } else if let Some(primitive) = target_param_tys
                .get(field_capture_count)
                .map(jvm_declared_ty)
                .filter(|ty| ty.is_jvm_scalar())
            {
                unbox_prim_from(&mut cw, &mut inv, Ty::obj("java/lang/Object"), primitive);
            } else if let Some(internal) = target_param_tys
                .get(field_capture_count)
                .map(jvm_declared_ty)
                .and_then(checkcast_internal)
            {
                let cref = cw.class_ref(&internal);
                inv.checkcast(cref);
            }
        }
    };
    // Push the call arguments (cast/unbox each erased `Object`).
    let mut call_arg_words = field_capture_tys
        .iter()
        .map(|ty| slot_words(*ty) as i32)
        .sum::<i32>()
        + match fr.dispatch {
            // The captured receiver already pushed above occupies one (reference) target slot.
            FrDispatch::StaticBound => target_param_tys
                .get(field_capture_count)
                .map_or(0, |t| slot_words(jvm_declared_ty(t)) as i32),
            _ => 0,
        };
    for (k, pt) in fr.param_tys.iter().enumerate().skip(first_arg) {
        function_reference_invoke::load_erased_function_argument(&mut cw, &mut inv, high_arity, k);
        let jt = ir_ty_to_jvm(pt);
        let target_jt = target_param_tys
            .get(k + target_offset)
            .map(jvm_declared_ty)
            .unwrap_or(jt);
        let value_class_unbox = fr
            .unbox_params
            .get(k)
            .and_then(|value| value.as_ref())
            .filter(|_| !jt.is_jvm_scalar());
        if value_class_unbox.is_some() {
            // `FunctionN.invoke` receives the boxed VALUE CLASS as Object. Its physical target can
            // use the underlying reference type (for example `Value(String)` -> `String`), but that
            // does not license casting the incoming object to the underlying type. The boxed class
            // owns the representation boundary: cast to it, then call `unbox-impl` below.
        } else if jt.is_jvm_scalar() && target_jt.is_jvm_scalar() {
            let adapter = semantic_scalar_adapter(*pt, jt);
            let wref = cw.class_ref(
                krusty::jvm::jvm_class_map::wrapper_internal(adapter).unwrap_or("java/lang/Object"),
            );
            inv.checkcast(wref);
            unbox_prim(&mut cw, &mut inv, adapter);
        } else if jt.is_jvm_scalar() && target_jt.is_reference() {
            let target = krusty::jvm::names::instanceof_internal_name(target_jt);
            if target != "java/lang/Object" {
                let cref = cw.class_ref(&target);
                inv.checkcast(cref);
            }
        } else if let Some(internal) = checkcast_internal(target_jt) {
            let cref = cw.class_ref(&internal);
            inv.checkcast(cref);
        }
        if let Some(vc) = value_class_unbox {
            emit_value_class_unbox_adapter(
                &mut cw,
                &mut inv,
                *vc,
                target_jt,
                fr.unbox_param_nullable.get(k).copied().unwrap_or(false),
            );
        }
        call_arg_words += slot_words(target_jt) as i32;
    }
    // Dispatch to the target.
    let ret_words = if target_returns_void {
        0
    } else {
        slot_words(target_ret_jvm) as i32
    };
    // A reference to a PRIVATE same-file static function can't invokestatic it from this
    // (separate) class — call its static owner's `access$<name>` accessor instead.
    let static_owner = StaticOwner::of(fr.call_owner);
    let static_call_name = if function_reference_target(ir, fr).is_some_and(|target| {
        static_accessors::routes_through_accessor(
            ir,
            env.local_delegate_access,
            static_owner == StaticOwner::Class(c.fq_name),
            target,
        )
    }) {
        format!("access${}", fr.call_name)
    } else {
        fr.call_name.clone()
    };
    match fr.dispatch {
        FrDispatch::Static | FrDispatch::StaticBound => {
            // A static of an interface is named by an `InterfaceMethodref`.
            let m = if static_owner.is_interface(ir) {
                cw.interface_methodref(&call_owner, &static_call_name, &call_desc)
            } else {
                cw.methodref(&call_owner, &static_call_name, &call_desc)
            };
            inv.invokestatic(m, call_arg_words, ret_words);
        }
        // A bound reference to a mapped-builtin member (`"KOTLIN"::get`) invokes the same PHYSICAL JVM
        // method a direct call would (`String.get` → `charAt`) — apply the backend's name mapping here too.
        _ if fr.call_interface => {
            let vn = mapped_builtin_virtual_name(
                call_owner_identity.expect("a virtual function reference has a class owner"),
                &fr.call_name,
                &call_desc,
            );
            let m = cw.interface_methodref(&call_owner, vn, &call_desc);
            inv.invokeinterface(m, call_arg_words, ret_words);
        }
        _ => {
            let vn = mapped_builtin_virtual_name(
                call_owner_identity.expect("a virtual function reference has a class owner"),
                &fr.call_name,
                &call_desc,
            );
            let m = cw.methodref(&call_owner, vn, &call_desc);
            inv.invokevirtual(m, call_arg_words, ret_words);
        }
    }
    // Adapt the result to `Object`: a `void` target yields the `Unit` singleton; a value-class-returning
    // reference boxes the erased underlying back to the value class; a plain primitive is wrapper-boxed.
    if target_returns_void {
        let unit = cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
        inv.getstatic(unit, 1);
    } else if coerce_unit {
        discard(target_ret_jvm, &mut inv);
        let unit = cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
        inv.getstatic(unit, 1);
    } else if let Some(owner) = &fr.box_ret {
        let owner = owner.render();
        // A value-class-returning reference: the target returns the ERASED underlying (primitive or the
        // reference underlying) — exactly what `call_desc` requested. Box it back to the value class via
        // `box-impl` so the `Function` result is the boxed VC (`X` object) the invariant requires — a VC in
        // a `FunctionN` slot is boxed. Without it a `typeAdapter::decode` returning `X` hands back the bare
        // underlying that the caller then `checkcast X`es → `ClassCastException`.
        let bi = cw.methodref(
            &owner,
            "box-impl",
            &format!("({})L{};", type_descriptor(target_ret_jvm), owner),
        );
        inv.invokestatic(bi, slot_words(target_ret_jvm) as i32, 1);
    } else if target_ret_jvm.is_jvm_scalar() {
        // `invoke` returns `Object` regardless of the target descriptor. Preserve the function
        // reference's semantic return while selecting that wrapper; the target carrier alone cannot
        // distinguish `UInt` from `Int`.
        box_prim_free(
            &mut cw,
            &mut inv,
            semantic_scalar_adapter(fr.ret_ty, target_ret_jvm),
        );
    }
    inv.areturn();
    env.run
        .finish_code::<0x0001>(&mut cw, "invoke", &invoke_desc, &mut inv, invoke_locals);
    // kotlinc visits a carrier's fields after its methods.
    if singleton {
        emit_singleton_instance_clinit(env.run, &mut cw, &fq);
        add_singleton_instance_field(&mut cw, &fq);
    }
    super::metadata_policy::finish_reference_class(cw, env, ir, c)
}

/// Leave a new runtime reference carrying `fr`'s identity on the stack, as kotlinc's
/// `FunctionAdapter.getFunctionDelegate` builds the reference a fun interface conversion wraps:
/// `new FunctionReferenceImpl(arity, owner.class, name, signature, flags)` (`AdaptedFunctionReference` for an adapted reference).
/// A value the class that fused a reference with its fun interface conversion stores for the
/// reference to bind: the class, and the field's name, descriptor and type.
pub(super) struct BoundField<'a> {
    pub class: &'a str,
    pub name: &'a str,
    pub descriptor: &'a str,
    pub ty: Ty,
    pub box_value_class: Option<krusty::ir::lambda_classes::DelegateBoundValueClass>,
    /// The value binds a context parameter, rather than the receiver.
    pub context: bool,
}

pub(super) fn emit_reference_delegate(
    ir: &IrFile,
    fr: &krusty::ir::FuncRef,
    bound: &[BoundField<'_>],
    facade: &str,
    code: &mut CodeBuilder,
    cw: &mut ClassWriter,
) {
    let physical_arity = u8::try_from(fr.param_tys.len())
        .expect("JVM function-reference arity must fit its runtime carrier");
    let target_param_tys = fr
        .local_target
        .map(|target| jvm_function_params(ir, target))
        .unwrap_or_else(|| jvm_tys(&fr.target_param_tys));
    let owner_class = fr.owner_class_or_facade(facade);
    let owner_class = krusty::jvm::names::array_class_descriptor(&owner_class)
        .unwrap_or_else(|| krusty::jvm::jvm_class_map::to_jvm_internal(&owner_class).to_string());
    let signature = reflected_signature(ir, fr, &target_param_tys, fr.call_owner);
    // The runtime class the carrier would extend, so a delegate equals the same reference stored
    // as a value.
    let runtime = if fr.adapted {
        "kotlin/jvm/internal/AdaptedFunctionReference"
    } else {
        "kotlin/jvm/internal/FunctionReferenceImpl"
    };
    let class = cw.class_ref(runtime);
    code.new_obj(class);
    code.dup();
    code.push_int(i32::from(physical_arity), cw);
    // The values the reference binds: the context arguments as one array, each boxed as the array
    // holds it, or the receiver as an object. The array waits in the first local, as kotlinc keeps it.
    // A release whose carrier shares one slot between a lone context and the receiver passes that
    // context as the receiver, like a bound receiver.
    let contexts = fr.bound_contexts as usize;
    let contexts_as_array = contexts > 0
        && !crate::function_references::context_uses_receiver_slot(ir, contexts, fr.bound);
    let mut bound_arguments = String::new();
    let mut bound_count = 0;
    if contexts_as_array {
        let object = cw.class_ref("java/lang/Object");
        code.push_int(
            i32::try_from(contexts).expect("a reference binds few contexts"),
            cw,
        );
        code.anewarray(object);
        code.astore(1);
        for (index, field) in bound.iter().filter(|field| field.context).enumerate() {
            code.aload(1);
            code.push_int(
                i32::try_from(index).expect("a reference binds few contexts"),
                cw,
            );
            push_bound_field(code, cw, field);
            code.array_store(0x53, 1);
        }
        code.aload(1);
        bound_arguments.push_str("[Ljava/lang/Object;");
        bound_count += 1;
    }
    let receiver = bound
        .iter()
        .find(|field| !field.context || !contexts_as_array);
    if let Some(receiver) = receiver {
        push_bound_field(code, cw, receiver);
        bound_arguments.push_str("Ljava/lang/Object;");
        bound_count += 1;
    }
    push_reflection_owner(code, cw, fr.owner_class, &owner_class);
    code.push_string(&fr.fn_name, cw);
    code.push_string(&signature, cw);
    code.push_int(fr.flags, cw);
    let constructor = cw.methodref(
        runtime,
        "<init>",
        &format!(
            "(I{}Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V",
            bound_arguments
        ),
    );
    code.invokespecial(constructor, 5 + bound_count, 0);
}

/// Load a stored bound value of the fused class as an object.
fn push_bound_field(code: &mut CodeBuilder, cw: &mut ClassWriter, field: &BoundField<'_>) {
    code.aload(0);
    let reference = cw.fieldref(field.class, field.name, field.descriptor);
    let carrier = jvm_value_ty(&field.ty);
    code.getfield(reference, slot_words(carrier) as i32);
    if let Some(boxed) = field.box_value_class {
        super::value_class_adapters::emit_value_class_box_adapter(
            cw,
            code,
            boxed.value_class,
            carrier,
            boxed.nullable,
        );
    } else {
        scalar_coercion::box_prim_free(cw, code, field.ty);
    }
}

/// The JVM signature a reference reflects its declaration as (`name(descriptor)result`).
pub(super) fn reflected_signature(
    ir: &IrFile,
    fr: &krusty::ir::FuncRef,
    target_param_tys: &[Ty],
    call_owner_identity: Option<krusty::types::TypeName>,
) -> String {
    use krusty::ir::FrDispatch;
    let first_arg = match fr.dispatch {
        FrDispatch::VirtualUnbound => 1usize,
        _ => 0,
    };
    // Reflection records the physical target descriptor without an unbound receiver.
    let mut signature_desc = String::from("(");
    let reflection_parameters = fr
        .reflection_target_param_tys
        .as_deref()
        .unwrap_or(target_param_tys);
    let reflection_first_arg = if fr.reflection_target_param_tys.is_none() {
        first_arg.max(usize::from(fr.reflection_receiver_parameter))
    } else {
        0
    };
    for pt in reflection_parameters.iter().skip(reflection_first_arg) {
        signature_desc.push_str(&ir_type_desc(pt));
    }
    signature_desc.push(')');
    let reflection_target_ret = fr.reflection_target_ret_ty.unwrap_or(fr.target_ret_ty);
    let signature_ret = if matches!(reflection_target_ret, Ty::Unit | Ty::Nothing) {
        "V".to_string()
    } else {
        type_descriptor(jvm_declared_ty(&reflection_target_ret))
    };
    signature_desc.push_str(&signature_ret);
    // A local function is reflected under the name its lifted function is finally emitted with.
    let reflection_name = match fr.reflected {
        krusty::ir::ReflectedCallable::LocalFunction(function) => {
            ir.functions[function as usize].name.as_str()
        }
        _ => fr.reflection_name.as_deref().unwrap_or(&fr.fn_name),
    };
    let signature_name = match fr.dispatch {
        FrDispatch::Static | FrDispatch::StaticBound => reflection_name,
        FrDispatch::VirtualUnbound | FrDispatch::VirtualBound => mapped_builtin_virtual_name(
            call_owner_identity.expect("a virtual function reference has a class owner"),
            reflection_name,
            &signature_desc,
        ),
    };
    fr.reflection_signature
        .clone()
        .unwrap_or_else(|| format!("{signature_name}{signature_desc}"))
}

/// Push the `Class` a carrier reflects its declaration's owner as, the way kotlinc's
/// `FunctionReferenceLowering` does: a primitive's `TYPE` for a member of a signed scalar
/// classifier, and the compiler's own `Intrinsics.Kotlin` symbol (a final nested class to kotlinc,
/// whatever the class file says) for a package builtin; otherwise the owner's mapped class.
fn push_reflection_owner(
    code: &mut CodeBuilder,
    cw: &mut ClassWriter,
    owner: Option<krusty::types::TypeName>,
    mapped: &str,
) {
    let scalar = owner
        .map(|owner| Ty::obj_name(owner).canonical_semantic())
        .filter(|ty| ty.is_jvm_scalar() && !ty.is_unsigned());
    if let Some(wrapper) = scalar.and_then(krusty::jvm::jvm_class_map::wrapper_internal) {
        let field = cw.fieldref(wrapper, "TYPE", "Ljava/lang/Class;");
        code.getstatic(field, 1);
        return;
    }
    if owner == Some(krusty::types::wk::kotlin_intrinsics_reflection_owner()) {
        cw.add_inner_class(krusty::jvm::classfile::InnerClassSpec {
            inner: mapped.to_string(),
            outer: Some(krusty::types::wk::kotlin_jvm_intrinsics().render()),
            name: Some(krusty::types::wk::KOTLIN_INTRINSICS_REFLECTION_OWNER.to_string()),
            access: 0x0019,
        });
    }
    code.ldc_class(mapped, cw);
}

/// The generic `Signature`s of a carrier's capture fields, each `None` where the descriptor already
/// says everything. kotlinc types a capture field by the captured value's declared type, so an object
/// cell is `Ref$ObjectRef<T>`: the field signs `Lkotlin/jvm/internal/Ref$ObjectRef<Ljava/lang/String;>;`
/// and the constructor that fills it takes the same type as a parameter.
struct CaptureSignatures {
    fields: Vec<Option<String>>,
    parameters: Vec<Option<String>>,
}

fn capture_signatures(ir: &IrFile, env: &EmitEnv, fr: &krusty::ir::FuncRef) -> CaptureSignatures {
    let formatter = JvmSignatureFormatter::new(ir, env);
    let declared = fr
        .local_target
        .map(|target| signature_function_params(ir, target))
        .unwrap_or_else(|| fr.target_param_tys.clone());
    let captures = &declared[fr.bound_contexts as usize..fr.field_capture_count as usize];
    CaptureSignatures {
        fields: captures
            .iter()
            .map(|ty| parameterized_sig(&formatter, ty))
            .collect(),
        parameters: captures
            .iter()
            .map(|ty| parameterized_sig_at(&formatter, ty, Wildcards::Declared))
            .collect(),
    }
}

impl CaptureSignatures {
    /// The constructor's `Signature`: each capture's parameterized type or its descriptor, then the
    /// bound receiver; `None` when no capture is parameterized.
    fn constructor(&self, descriptors: &[String], contexts: bool, bound: bool) -> Option<String> {
        if self.parameters.iter().all(Option::is_none) {
            return None;
        }
        let mut signature = String::from("(");
        for (parameter, descriptor) in self.parameters.iter().zip(descriptors) {
            signature.push_str(parameter.as_deref().unwrap_or(descriptor));
        }
        if contexts {
            signature.push_str("[Ljava/lang/Object;");
        }
        if bound {
            signature.push_str("Ljava/lang/Object;");
        }
        signature.push_str(")V");
        Some(signature)
    }
}
