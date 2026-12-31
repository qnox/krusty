//! The class kotlinc writes for a lambda `LambdaMetafactory` cannot build (see
//! `crate::lambda_classes`).
//!
//! `final class X extends Object implements FunctionN<…>`, in kotlinc's member order: the
//! constructor, which stores each captured value in its final synthetic field before `Object()`;
//! the lambda's body as the class's specialized `invoke`; the erased `FunctionN.invoke` bridge to
//! it; and, for a lambda that captures nothing, the `<clinit>` of its `INSTANCE`. A SAM-converted
//! lambda's class implements its functional interface instead, raw, declaring the interface's type
//! parameters, and bridges the interface method's declared slot.

use super::*;
use krusty::types::TyKind;

/// The `LambdaMetafactory.altMetafactory` bootstrap-method descriptor: the call site carries flags
/// and extra arguments (here the bridges) in a trailing array.
pub(super) const LMF_ALT_METAFACTORY_DESC: &str =
    "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;\
Ljava/lang/invoke/MethodType;[Ljava/lang/Object;)Ljava/lang/invoke/CallSite;";

/// `LambdaMetafactory.FLAG_BRIDGES`: the call site lists additional method types to bridge.
pub(super) const LMF_FLAG_BRIDGES: i32 = 4;

/// Write the class of the lambda `c` realizes.
pub(super) fn emit_lambda_class(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    lambda: &krusty::ir::IrLambdaClass,
    facade: &str,
    env: &EmitEnv,
    opts: &EmitOptions,
) -> Vec<u8> {
    const OBJECT: &str = "java/lang/Object";
    const LAMBDA: &str = "kotlin/jvm/internal/Lambda";
    let class = c.fq_name();
    let arity = u8::try_from(lambda.bridge.param_tys.len())
        .expect("a lambda class's arity fits a numbered FunctionN");
    // The class's generic header: `Object`, then the function type it implements — except when
    // kotlinc's `hasNothingInNonContravariantPosition` leaves that supertype raw (no `Signature`).
    let formatter = JvmSignatureFormatter::new(ir, env);
    // Outside `-Xlambdas=class`, a function type wider than `Function22` is a `FunctionN`:
    // kotlinc's lambda class for it extends `Object`, not `Lambda`, and writes no reflection record.
    let extends_lambda = c.superclass == krusty::types::type_name(LAMBDA);
    // A source lambda class carries kotlinc's reflection record. It extends `Lambda` only for
    // `-Xlambdas=class`; a SAM class uses the source record while extending `Object`.
    let wide_function_lambda = lambda.sam.is_none() && !extends_lambda;
    let reflection = match &lambda.lambda_origin {
        Some(origin) if wide_function_lambda || origin.deep_copy => None,
        Some(origin) => {
            // A SAM lambda's class is typed by the SAM interface at its source expression, so
            // `lambda.function_type` is the interface type rather than a function type. The
            // checked target already owns the exact logical method shape (including generic
            // substitution and receiver/context roles); use its source callable view for the
            // lambda metadata record. The SAM method's suspend bit describes the target method,
            // while `source_suspend` describes the lambda value being converted.
            let function_type = lambda.sam.as_ref().map_or(lambda.function_type, |target| {
                krusty::types::Ty::fun_with_shape(
                    target.parameters.clone(),
                    target.result,
                    target.context_count as usize,
                    target.has_receiver,
                    target.source_suspend,
                )
            });
            match class_lambda_reflection::reflect_source(
                ir,
                function_type,
                lambda.invoke,
                origin,
                lambda
                    .sam
                    .as_ref()
                    .map_or("invoke", |target| target.method.as_str()),
                &formatter,
                opts.annotations_in_metadata,
            ) {
                Ok(reflection) => Some(reflection),
                Err(error) => {
                    env.run.set_emit_error(error);
                    None
                }
            }
        }
        None => None,
    };
    let superclass = if extends_lambda { LAMBDA } else { OBJECT };
    let signature = match &lambda.sam {
        Some(_) if lambda.sam_reference => None,
        Some(target) => sam_class_signature(&formatter, target),
        None if lambda.raw_supertype => None,
        None => formatter
            .ty_at(&lambda.function_type, Wildcards::Supertype)
            .map(|function| format!("L{superclass};{function}")),
    };
    let mut cw = new_registered_writer_generic(env, &class, signature.as_deref(), superclass, opts);
    if let Some(signature) = &signature {
        cw.set_signature(signature);
    }
    let public_class = super::inline_class_is_public(ir, c.enclosure, lambda.public_inline);
    cw.set_access(
        0x0010 | 0x0020 | u16::from(public_class) | if lambda.sam_reference { 0x1000 } else { 0 },
    ); // FINAL | SUPER | publication | SYNTHETIC reference

    // A class built in a lambda whose every use an inline call spliced has no method of that
    // lambda around it: it is enclosed by the scope the lambda is written in, as kotlinc encloses
    // a class declared in `suspendCoroutine`'s block by the `invokeSuspend` it was spliced into.
    let enclosure = match (env.inner_classes.enclosure_of(c).cloned(), c.enclosure) {
        (Some(_), Some(krusty::ir::IrEnclosure::Function(function)))
            if ir.lambda_origins.contains_key(&function)
                && super::lambda_implementation_placement::standalone_method_is_elided(
                    ir, function, env,
                ) =>
        {
            super::enclosure::lambda_body_enclosure(ir, env.override_results, function, facade)
        }
        (enclosure, _) => enclosure,
    };
    if let Some((owner, method)) = enclosure {
        super::enclosure::write_enclosure(&mut cw, &owner, method.as_ref());
    }
    let origin = lambda.inline_origin.then(|| {
        super::enclosure::start_inline_class_source_map(
            ir,
            env.override_results,
            c,
            Some(lambda.invoke),
            facade,
            &mut cw,
        )
    });
    let regenerated_inline_class = origin.as_ref().is_some_and(|origin| origin.regenerated);
    let replaced_declaration_enclosure = origin.and_then(|origin| origin.declaration_enclosure);
    match &lambda.sam {
        Some(target) => cw.add_interface(&target.classifier.render()),
        None => cw.add_interface(&jvm_function_interface(arity)),
    }
    if lambda.function_delegate.is_some() {
        cw.add_interface("kotlin/jvm/internal/FunctionAdapter");
    }
    if let Some((owner, Some((name, descriptor)))) = replaced_declaration_enclosure {
        cw.retain_replaced_enclosing_method(&owner, &name, &descriptor);
    }
    delegated_property_array::declare(env, c.fq_name, &mut cw);

    // Each captured value's field, typed by the value's declared type. A declaration lambda's
    // shared cell is a generic `Ref$ObjectRef<T>` whose field and constructor carry a `Signature`;
    // a call-site-regenerated anonymous object deliberately omits those signatures.
    let regenerated = ir.specialized_functions.contains_key(&lambda.invoke);
    let captures = c
        .fields
        .iter()
        .enumerate()
        .map(|(index, field)| Capture {
            names: crate::capture_names::lambda_class_capture(ir, lambda, index)
                .expect("every field of a lambda class stores one of its captures"),
            constructor_local: !lambda.captures.get(index).is_some_and(|capture| {
                matches!(
                    capture,
                    krusty::ir::IrLambdaCapture::Value { inlined: true, .. }
                )
            }),
            ty: jvm_value_ty(&field.ty),
            semantic: field.ty,
            descriptor: ir_type_desc(&field.ty),
            // A call-site-regenerated anonymous object carries the declaration-erased descriptor
            // but publishes no capture-field or constructor generic signature. Its exact
            // specialization identity was recorded before its emitted name existed.
            signature: if regenerated {
                None
            } else {
                capture_signature(&formatter, &field.ty, Wildcards::Suppressed)
            },
            parameter_signature: if regenerated {
                None
            } else {
                capture_signature(&formatter, &field.ty, Wildcards::Declared)
            },
        })
        .collect::<Vec<_>>();
    let constructor = format!(
        "({})V",
        captures
            .iter()
            .map(|capture| capture.descriptor.as_str())
            .collect::<String>()
    );
    let constructor_signature = captures
        .iter()
        .any(|capture| capture.parameter_signature.is_some())
        .then(|| {
            let parameters = captures
                .iter()
                .map(|capture| {
                    capture
                        .parameter_signature
                        .as_deref()
                        .unwrap_or(&capture.descriptor)
                })
                .collect::<String>();
            format!("({parameters})V")
        });
    cw.seed_utf8("<init>");
    cw.seed_utf8(&constructor);
    if let Some(signature) = &constructor_signature {
        cw.seed_utf8(signature);
    }
    let words = 1 + captures
        .iter()
        .map(|capture| slot_words(capture.ty))
        .sum::<u16>();
    let mut code = CodeBuilder::new(words);
    let mut slot = 1u16;
    for capture in &captures {
        code.aload(0);
        load(capture.ty, slot, &mut code);
        let reference = cw.fieldref(&class, &capture.names.field, &capture.descriptor);
        code.putfield(reference, slot_words(capture.ty) as i32 + 1);
        slot += slot_words(capture.ty);
    }
    code.aload(0);
    if extends_lambda {
        // `Lambda(arity)`: the source arity the lambda's function type declares.
        code.push_int(i32::from(arity), &mut cw);
        let lambda_init = cw.methodref(LAMBDA, "<init>", "(I)V");
        code.invokespecial(lambda_init, 1, 0);
    } else {
        let object = cw.methodref(OBJECT, "<init>", "()V");
        code.invokespecial(object, 0, 0);
    }
    code.ret_void();
    // Anonymous-object regeneration drops only a transferred capture's declaration-local row.
    // Its physical parameter still advances the slot used by every following capture.
    let mut locals = vec![("this".to_string(), format!("L{class};"), 0u16)];
    let mut parameter_slot = 1u16;
    for capture in &captures {
        if capture.constructor_local {
            locals.push((
                capture.names.parameter.clone(),
                capture.descriptor.clone(),
                parameter_slot,
            ));
        }
        parameter_slot += slot_words(capture.ty);
    }
    cw.reserve_method_lvt(&locals);
    if lambda.public_inline {
        env.run.finish_code_sig::<0x0001>(
            &mut cw,
            "<init>",
            &constructor,
            &mut code,
            words,
            constructor_signature.as_deref(),
        );
    } else {
        env.run.finish_code_sig::<0x0000>(
            &mut cw,
            "<init>",
            &constructor,
            &mut code,
            words,
            constructor_signature.as_deref(),
        );
    }
    cw.set_method_debug("<init>", &constructor, None, &locals);
    if env.java_parameters {
        // `-java-parameters` reflects each capture under its field's name, compiler-generated.
        let reflected = captures
            .iter()
            .map(|capture| (Some(capture.names.field.clone()), 0x1000))
            .collect::<Vec<_>>();
        cw.set_method_parameters("<init>", &constructor, &reflected);
    }
    for capture in &captures {
        cw.add_field_late_sig(
            0x1010, // FINAL | SYNTHETIC
            &capture.names.field,
            &capture.descriptor,
            capture.signature.as_deref(),
            None,
            None,
        );
    }

    emit_method(
        ir,
        lambda.invoke,
        MethodSlot {
            static_owner: StaticOwner::Class(c.fq_name),
            instance: true,
        },
        &class,
        facade,
        &mut cw,
        env,
    );
    for &method in &c.methods {
        if method != lambda.invoke {
            emit_method(
                ir,
                method,
                MethodSlot {
                    static_owner: StaticOwner::Class(c.fq_name),
                    instance: false,
                },
                &class,
                facade,
                &mut cw,
                env,
            );
        }
    }
    if let (Some(delegate), Some(target)) = (&lambda.function_delegate, &lambda.sam) {
        sam_wrapper_class::emit_function_adapter(
            &mut cw,
            &class,
            &target.classifier.render(),
            false,
            |cw, code| {
                let bound = captures
                    .iter()
                    .enumerate()
                    .map(|(index, capture)| function_reference_class::BoundField {
                        class: &class,
                        name: &capture.names.field,
                        descriptor: &capture.descriptor,
                        ty: capture.semantic,
                        box_value_class: delegate.bound_field_boxes.get(index).copied().flatten(),
                        context: index >= usize::from(delegate.reference.bound),
                    })
                    .collect::<Vec<_>>();
                function_reference_class::emit_reference_delegate(
                    ir,
                    &delegate.reference,
                    &bound,
                    facade,
                    code,
                    cw,
                )
            },
        );
    }
    match &lambda.sam {
        Some(target) => emit_sam_bridges(ir, env.run, &mut cw, &class, lambda, target),
        None => function_reference_invoke::emit_reference_invoke_bridge(
            ir,
            env.run,
            &mut cw,
            &class,
            function_reference_invoke::InvokeBridgeTarget {
                bridge: &lambda.bridge,
                suspend: false,
                invoke: lambda.invoke,
                arity,
            },
        ),
    }
    // A transferred inline capture preserves per-expansion closure identity even when transfer
    // leaves no fields. Other capture-free specializations retain kotlinc's singleton shape.
    let fresh_instance = ir
        .specialized_functions
        .get(&lambda.invoke)
        .is_some_and(|specialization| specialization.consumed_inline_capture);
    let singleton = captures.is_empty() && !fresh_instance;
    if singleton || delegated_property_array::exists(env, c.fq_name) {
        emit_initialization(ir, c, &class, facade, env, &mut cw, singleton);
    }
    if singleton {
        match lambda
            .sam
            .as_deref()
            .filter(|_| !lambda.sam_reference)
            .and_then(sam_instance_signature(&class))
        {
            // The instance of a class declaring the interface's type parameters is typed by them.
            Some(signature) => {
                cw.add_field_sig(0x0019, "INSTANCE", &format!("L{class};"), Some(&signature))
            }
            None => add_singleton_instance_field(&mut cw, &class),
        }
    }
    if regenerated_inline_class {
        // AnonymousObjectTransformer visits the copied class's InnerClasses rows before it writes
        // the retained metadata and replaces EnclosingMethod. Seed only the rows this class keeps;
        // the final writer's later visits then deduplicate them in the same order.
        cw.seed_inner_class_names();
    }
    if lambda.public_inline {
        let visibility = if public_class {
            super::metadata_policy::SYNTHETIC_PUBLIC
        } else {
            super::metadata_policy::SYNTHETIC_LOCAL
        };
        let mut xi = super::metadata_policy::synthetic_class_xi(visibility);
        if lambda.public_inline_abi
            && super::metadata_policy::in_public_inline_scope(ir, c.enclosure)
        {
            xi |= super::metadata_policy::METADATA_PUBLIC_ABI_FLAG;
        }
        // A `-Xlambdas=class` default lambda records its source function like any other.
        let (d1, d2) = reflection
            .as_ref()
            .map_or((&[][..], &[][..]), |reflection| {
                (&reflection.d1[..], &reflection.d2[..])
            });
        cw.set_kotlin_metadata(3, env.metadata_stamp, xi, d1, d2);
        env.run.finish_class(cw)
    } else if let Some(reflection) = &reflection {
        let xi =
            super::metadata_policy::synthetic_class_xi(super::metadata_policy::SYNTHETIC_LOCAL);
        cw.set_kotlin_metadata(3, env.metadata_stamp, xi, &reflection.d1, &reflection.d2);
        env.run.finish_class(cw)
    } else {
        finish_local_synthetic_class(cw, env)
    }
}

fn emit_initialization(
    ir: &IrFile,
    class: &IrClass,
    internal: &str,
    facade: &str,
    env: &EmitEnv<'_>,
    writer: &mut ClassWriter,
    singleton: bool,
) {
    writer.seed_utf8("<clinit>");
    writer.seed_utf8("()V");
    let mut emitter = Emitter::new(
        ir,
        writer,
        env,
        EmitterOwner {
            static_owner: Some(StaticOwner::Class(class.fq_name)),
            owner: internal,
            facade,
        },
        Ty::Unit,
        std::iter::empty(),
    );
    emitter.enter_class_initializer(env.signature_symbols);
    let mut code = CodeBuilder::new(0);
    emitter.emit_delegated_property_array(env, class.fq_name, internal, &mut code);
    if delegated_property_array::exists(env, class.fq_name) {
        emitter.cw.omit_method_lines("<clinit>", "()V");
    }
    if singleton {
        // A class whose own function type names a reified parameter constructs an unspecialized
        // instance of itself. kotlinc marks only that; a class whose methods alone use one is
        // marked where its instance is loaded, and a call-site copy is specialized.
        if class
            .lambda
            .as_ref()
            .is_some_and(|lambda| lambda.requires_reification)
        {
            let marker = emitter.cw.methodref(
                "kotlin/jvm/internal/Intrinsics",
                "needClassReification",
                "()V",
            );
            code.invokestatic(marker, 0, 0);
        }
        let classifier = emitter.cw.class_ref(internal);
        let constructor = emitter.cw.methodref(internal, "<init>", "()V");
        let field = emitter
            .cw
            .fieldref(internal, "INSTANCE", &format!("L{internal};"));
        code.new_obj(classifier);
        code.dup();
        code.invokespecial(constructor, 0, 0);
        code.putstatic(field, 1);
    }
    code.ret_void();
    let locals = emitter.frame.max();
    env.run
        .finish_code::<0x0008>(emitter.cw, "<clinit>", "()V", &mut code, locals);
}

/// The generic `Signature` of a captured value's field or constructor parameter: a parameterized
/// type, or a type parameter of the enclosing declaration (`TT;`), which the class names through
/// its `EnclosingMethod`.
fn capture_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ty: &Ty,
    wildcards: Wildcards,
) -> Option<String> {
    match ty.non_null().kind() {
        TyKind::TyParam(..) => formatter.ty_at(ty, wildcards),
        _ => parameterized_sig_at(formatter, ty, wildcards),
    }
}

/// A captured value's field, as the constructor and `invoke` spell it.
struct Capture {
    names: crate::capture_names::CaptureNames,
    /// Whether the regenerated constructor retains this parameter's debug-local row.
    constructor_local: bool,
    ty: Ty,
    /// The type the capture has before its JVM carrier is chosen: an unsigned value is boxed as
    /// its value class, not as the wrapper of its carrier.
    semantic: Ty,
    descriptor: String,
    signature: Option<String>,
    parameter_signature: Option<String>,
}

/// The class `Signature` of a SAM lambda class: kotlinc declares the interface's own type
/// parameters on the class and implements the interface raw (`<T:Ljava/lang/Object;>…LK;`). A
/// class over a non-generic interface has no `Signature`.
fn sam_class_signature(
    formatter: &JvmSignatureFormatter<'_>,
    target: &krusty::ir::IrSamTarget,
) -> Option<String> {
    if target.type_parameters.is_empty() {
        return None;
    }
    let generic = krusty::ir::IrGenericSig {
        type_params: target
            .type_parameters
            .iter()
            .map(|parameter| krusty::ir::IrTypeParameter {
                name: krusty::types::type_parameter_source_name(&parameter.name).to_string(),
                semantic_name: parameter.name.clone(),
                erased_upper_bound: krusty::ir::erased_upper_bound(&parameter.bounds),
                bounds: parameter.bounds.clone(),
                variance: krusty::types::TypeVariance::Invariant,
                reified: false,
                captured_from_enclosing: false,
            })
            .collect(),
        params: Vec::new(),
        ret: None,
        supers: Vec::new(),
    };
    let mut signature = super::type_parameter_signatures::jvm_type_params(formatter, &generic)?;
    signature.push_str("Ljava/lang/Object;");
    signature.push_str(&format!("L{};", target.classifier.render()));
    Some(signature)
}

/// The `Signature` of a SAM lambda class's `INSTANCE`, which applies the class to its own type
/// parameters (`LX<TT;>;`).
fn sam_instance_signature(class: &str) -> impl Fn(&krusty::ir::IrSamTarget) -> Option<String> + '_ {
    move |target| {
        (!target.type_parameters.is_empty()).then(|| {
            let arguments = target
                .type_parameters
                .iter()
                .map(|parameter| {
                    format!(
                        "T{};",
                        krusty::types::type_parameter_source_name(&parameter.name)
                    )
                })
                .collect::<String>();
            format!("L{class}<{arguments}>;")
        })
    }
}

/// The interface method's erased JVM slots for a SAM conversion: its declared parameters and
/// result as the value-class pass published them, a suspend method's continuation and `Object`
/// result, and a scalar result boxed where the method overrides a reference one.
fn erased_sam_slots(ir: &IrFile, impl_fn: u32, target: &krusty::ir::IrSamTarget) -> (Vec<Ty>, Ty) {
    let (parameters, result) = ir
        .lambda_sam_jvm_signature
        .get(&impl_fn)
        .map(|(parameters, result)| (parameters.as_slice(), *result))
        .unwrap_or((
            target.declared_parameters.as_slice(),
            target.declared_result,
        ));
    let mut parameters = krusty::jvm::method_descriptors::jvm_tys(parameters);
    let result = if target.suspend {
        parameters.push(crate::sam_slots::continuation_slot(Some(
            target.method_target,
        )));
        Ty::obj("java/lang/Object")
    } else if crate::override_results::boxes_sam_result(target) {
        krusty::jvm::method_descriptors::jvm_declared_ty(&Ty::nullable(result))
    } else {
        krusty::jvm::method_descriptors::jvm_declared_ty(&result)
    };
    (parameters, result)
}

/// A SAM lambda class's bridge from the interface method, under its declared (mangled) name and
/// erased descriptor, to the class's specialized method. Each argument whose erased slot differs
/// from the specialized one is cast, or unboxed (a value class through its `unbox-impl`); a result
/// is boxed back where the erased slot is a reference. Nothing bridges when the specialized
/// method already is the interface slot.
fn emit_sam_bridges(
    ir: &IrFile,
    run: &EmitRun,
    cw: &mut ClassWriter,
    class: &str,
    lambda: &krusty::ir::IrLambdaClass,
    target: &krusty::ir::IrSamTarget,
) {
    let invoke = lambda.invoke;
    let function = &ir.functions[invoke as usize];
    let specialized = method_descriptor(
        &jvm_function_params(ir, invoke),
        jvm_declared_ty(&function.ret),
    );
    // The interface method's declared slots, then each declaration of its override family the
    // checker froze (a generic parent's erased member), as kotlinc bridges every overridden
    // signature the class's method does not already wear.
    let mut slots = vec![erased_sam_slots(ir, invoke, target)];
    for erased in sam_family_slots(target) {
        if !slots.contains(&erased) {
            slots.push(erased);
        }
    }
    let mut written = Vec::new();
    for (erased_parameters, erased_result) in slots {
        let erased = method_descriptor(&erased_parameters, erased_result);
        if (target.method == function.name && erased == specialized) || written.contains(&erased) {
            continue;
        }
        emit_sam_bridge(
            ir,
            run,
            cw,
            class,
            lambda,
            target,
            (&erased_parameters, erased_result),
        );
        written.push(erased);
    }
}

/// One bridge of [`emit_sam_bridges`], at the erased slots `erased_parameters`/`erased_result`.
fn emit_sam_bridge(
    ir: &IrFile,
    run: &EmitRun,
    cw: &mut ClassWriter,
    class: &str,
    lambda: &krusty::ir::IrLambdaClass,
    target: &krusty::ir::IrSamTarget,
    (erased_parameters, erased_result): (&[Ty], Ty),
) {
    let invoke = lambda.invoke;
    let bridge = &lambda.bridge;
    let function = &ir.functions[invoke as usize];
    let parameters = jvm_function_params(ir, invoke);
    let result = jvm_declared_ty(&function.ret);
    let specialized = method_descriptor(&parameters, result);
    let erased = method_descriptor(erased_parameters, erased_result);
    let erased_words: u16 = erased_parameters.iter().map(|ty| slot_words(*ty)).sum();
    cw.seed_utf8(&target.method);
    cw.seed_utf8(&erased);
    let mut code = CodeBuilder::new(1 + erased_words);
    code.aload(0);
    let mut slot = 1u16;
    for (index, (&parameter, &slot_ty)) in parameters.iter().zip(erased_parameters).enumerate() {
        load(slot_ty, slot, &mut code);
        slot += slot_words(slot_ty);
        // A slot the interface declares as the value class itself already carries its carrier.
        let boxed_value_class =
            bridge
                .unbox_params
                .get(index)
                .copied()
                .flatten()
                .filter(|&value_class| {
                    declares_other_than(target.declared_parameters.get(index), value_class)
                });
        if let Some(value_class) = boxed_value_class {
            emit_value_class_unbox_adapter(
                cw,
                &mut code,
                value_class,
                parameter,
                // A primitive carrier cannot join the null branch's `aconst_null`.
                bridge.unbox_param_nullable[index] && !parameter.is_jvm_scalar(),
            );
        } else if type_descriptor(slot_ty) != type_descriptor(parameter) {
            if parameter.is_jvm_scalar() {
                let semantic = bridge.param_tys.get(index).copied().unwrap_or(parameter);
                unbox_prim_from(
                    cw,
                    &mut code,
                    slot_ty,
                    semantic_scalar_adapter(semantic, parameter),
                );
            } else {
                let boxed_internal = if slot_ty.is_jvm_scalar() {
                    box_prim_free(cw, &mut code, slot_ty);
                    slot_ty.jvm_boxed_ref().and_then(Ty::obj_internal)
                } else {
                    None
                };
                if let Some(internal) = checkcast_internal(parameter) {
                    if boxed_internal.is_none_or(|boxed| !boxed.matches(&internal)) {
                        let class_ref = cw.class_ref(&internal);
                        code.checkcast(class_ref);
                    }
                }
            }
        }
    }
    let argument_words: u16 = parameters.iter().map(|ty| slot_words(*ty)).sum();
    let method = cw.methodref(class, &function.name, &specialized);
    code.invokevirtual(method, argument_words as i32, slot_words(result) as i32);
    let void = |ty: Ty| matches!(ty, Ty::Unit | Ty::Nothing);
    if void(result) && !void(erased_result) {
        let unit = cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
        code.getstatic(unit, 1);
    } else if let Some(value_class) = bridge
        .box_ret
        .filter(|&value_class| declares_other_than(Some(&target.declared_result), value_class))
    {
        emit_value_class_box_adapter(
            cw,
            &mut code,
            value_class,
            result,
            bridge.ret_ty.is_nullable(),
        );
    } else if type_descriptor(result) != type_descriptor(erased_result) && result.is_jvm_scalar() {
        box_prim_free(
            cw,
            &mut code,
            semantic_scalar_adapter(bridge.ret_ty, result),
        );
    }
    emit_return(erased_result, &mut code);
    // The bridge's table names the interface method's declared parameters.
    let identities = crate::parameter_names::resolved_local_variables(
        &target.parameter_identities,
        &target.declared_parameters,
        &target.method,
    );
    let omits_unnamed = ir
        .reference
        .has(krusty::kotlin_version::Quirk::LambdaBridgeOmitsUnnamedJavaParameter);
    let mut locals = vec![("this".to_string(), format!("L{class};"), 0u16)];
    let mut slot = 1u16;
    for (index, &slot_ty) in erased_parameters.iter().enumerate() {
        if let Some(Some(name)) = identities.get(index) {
            locals.push((name.clone(), type_descriptor(slot_ty), slot));
        } else if let (false, Some(krusty::fir::ResolvedParameterIdentity::Unnamed { ordinal })) =
            (omits_unnamed, target.parameter_identities.get(index))
        {
            locals.push((
                crate::parameter_names::unnamed_bridge_parameter(*ordinal as u32),
                type_descriptor(slot_ty),
                slot,
            ));
        } else if target.suspend && index == target.parameter_identities.len() {
            // The continuation slot a suspend interface method gains in its CPS form.
            locals.push(("$completion".to_string(), type_descriptor(slot_ty), slot));
        }
        slot += slot_words(slot_ty);
    }
    cw.reserve_method_lvt(&locals);
    run.finish_code::<0x1041>(cw, &target.method, &erased, &mut code, 1 + erased_words);
    let line = ir
        .function_position(invoke)
        .decl_line
        .filter(|&line| line != 0);
    cw.set_method_debug(&target.method, &erased, line.map(|line| (0, line)), &locals);
}

/// Whether an interface slot declared as `declared` carries `value_class` boxed: any declaration
/// but the value class itself, which erases to its carrier.
fn declares_other_than(declared: Option<&Ty>, value_class: krusty::types::TypeName) -> bool {
    declared.is_none_or(|declared| declared.non_null().obj_internal() != Some(value_class))
}

/// The error for a lambda that requires a real class but whose exact shape the lambda-class pass
/// could not realize. Emission must fail rather than silently selecting indy or the legacy shim.
pub(super) fn unrealized(ir: &IrFile, lambda: u32) -> String {
    format!(
        "internal error: lambda {} requires a realized Kotlin lambda class, but its shape is not \
         supported yet",
        ir.functions[lambda as usize].name
    )
}

/// JVM descriptors passed to `LambdaMetafactory` for one selected SAM conversion.
pub(super) struct SamBootstrapDescriptors {
    pub(super) erased_method: String,
    pub(super) instantiated_method: String,
}

/// The erased slots of the declarations of `target`'s override family other than its own method,
/// as the checker froze them: a generic parent's member the interface method overrides. Both
/// realizations of a SAM conversion bridge exactly these, the class strategy as methods
/// ([`emit_sam_bridges`]) and `altMetafactory` as the call site's bridge list
/// ([`sam_bridge_descriptors`]).
fn sam_family_slots(target: &krusty::ir::IrSamTarget) -> Vec<(Vec<Ty>, Ty)> {
    crate::sam_slots::family_slots(target, krusty::jvm::method_descriptors::jvm_tys, |result| {
        krusty::jvm::method_descriptors::jvm_declared_ty(&result)
    })
}

/// The erased descriptors, other than the interface method's own (`erased`), under which the
/// interface's override family declares the method: `Local.value(): String` overriding
/// `Root<T>.value(): T` also answers `value()Ljava/lang/Object;`.
/// `LambdaMetafactory.altMetafactory` implements each as a bridge, as kotlinc's call site asks
/// for them. A conversion whose bridges the metafactory cannot adapt is a class
/// (`factory_adaptation::sam_conflict`), so none reaches this call site.
pub(super) fn sam_bridge_descriptors(
    target: &krusty::ir::IrSamTarget,
    erased: &str,
) -> Vec<String> {
    if target.suspend || target.has_receiver || target.context_count != 0 {
        return Vec::new();
    }
    let mut bridges = Vec::new();
    for (parameters, result) in sam_family_slots(target) {
        let descriptor = krusty::jvm::names::method_descriptor(&parameters, result);
        if descriptor != erased && !bridges.contains(&descriptor) {
            bridges.push(descriptor);
        }
    }
    bridges
}

/// Build the erased SAM and instantiated method descriptors once for class-mode selection and
/// indy emission. Keeping this at the lambda-class boundary prevents a representation decision
/// from drifting away from the actual bootstrap arguments.
pub(super) fn sam_bootstrap_descriptors(
    ir: &IrFile,
    impl_fn: u32,
    target: &krusty::ir::IrSamTarget,
    captures: usize,
) -> Result<SamBootstrapDescriptors, &'static str> {
    let impl_params = super::declaration_types::jvm_function_params(ir, impl_fn);
    let lam_tys = impl_params
        .get(captures..)
        .ok_or("lambda implementation has fewer parameters than captured values")?;
    let impl_ret =
        krusty::jvm::method_descriptors::jvm_declared_ty(&ir.functions[impl_fn as usize].ret);
    let (sam_parameters, sam_result) = erased_sam_slots(ir, impl_fn, target);
    let erased_method = krusty::jvm::names::method_descriptor(&sam_parameters, sam_result);
    let (sam_params, sam_ret) = krusty::jvm::names::parse_method_descriptor(&erased_method)
        .ok_or("selected SAM descriptor is malformed")?;
    if sam_params.len() != lam_tys.len() {
        return Err("selected SAM descriptor has the wrong parameter count");
    }
    // The instantiated method type is the interface method specialized to the converted type:
    // `Comparator<String> { a: CharSequence, b: CharSequence -> … }` is instantiated at
    // `(String, String)`, not at the wider types the lambda writes. A parameter read through a
    // contravariant projection (`Comparator<in T>`) has no specialized type to instantiate at, so
    // it stays the implementation's own; when a suspend implementation's parameter count differs
    // from the specialized signature (due to its trailing continuation), every slot keeps the
    // implementation's own type. So does a slot whose specialization erases to `Object` (or an
    // array of it) while the implementation takes a narrower reference class (`Pair2<Left & Right>`
    // for written `a: Left, b: Right`): `Object` does not convert to the implementation's
    // parameter. The same holds for a specialization that erases through a bound (including
    // `Array<T>`) to a non-`Object` class the written parameter does not widen to (a type
    // parameter bounded by `Left` and `Right` erases to `Left`), which kotlinc instantiates
    // anyway and fails to link.
    let fixes_bound_erasure = !ir
        .reference
        .has(krusty::kotlin_version::Quirk::JvmSamLambdaBoundErasedSlotFailsToLink);
    let specialized = krusty::jvm::method_descriptors::jvm_tys(&target.parameters);
    let instantiated: Vec<Ty> = if specialized.len() == lam_tys.len() {
        specialized
            .iter()
            .zip(lam_tys)
            .enumerate()
            .map(|(index, (&specialized, &own))| {
                let spec_desc = krusty::jvm::names::type_descriptor(specialized);
                let own_desc = krusty::jvm::names::type_descriptor(own);
                let erased_wider = erased_slot_wider_to_top(&spec_desc, &own_desc);
                let bound_erased = fixes_bound_erasure
                    && specialized != own
                    && !is_erased_top(&own_desc)
                    && erases_through_a_bound(target.parameters[index]);
                if erased_wider
                    || bound_erased
                    || target
                        .contravariant_parameters
                        .get(index)
                        .copied()
                        .unwrap_or(false)
                {
                    own
                } else {
                    specialized
                }
            })
            .collect()
    } else {
        lam_tys.to_vec()
    };
    let params: String = instantiated
        .iter()
        .zip(sam_params)
        .map(|(&logical, physical)| {
            if super::descriptor_is_reference(physical) {
                super::boxed_descriptor(logical)
            } else {
                krusty::jvm::names::type_descriptor(logical)
            }
        })
        .collect();
    let ret = if sam_ret == "V" {
        "V".to_string()
    } else if super::descriptor_is_reference(sam_ret) {
        super::boxed_descriptor(impl_ret)
    } else {
        krusty::jvm::names::type_descriptor(impl_ret)
    };
    Ok(SamBootstrapDescriptors {
        erased_method,
        instantiated_method: format!("({params}){ret}"),
    })
}

/// Whether the instantiated descriptor has the one mismatch this class strategy repairs: an
/// `Object` slot against a more specific erased reference bound. Other impossible adaptations are
/// frontend errors and must not silently select a backend fallback.
fn has_bounded_erasure_mismatch(sam: &str, instantiated: &str) -> bool {
    let Some((sam_params, sam_ret)) = krusty::jvm::names::parse_method_descriptor(sam) else {
        return false;
    };
    let Some((inst_params, inst_ret)) = krusty::jvm::names::parse_method_descriptor(instantiated)
    else {
        return false;
    };
    sam_params.len() == inst_params.len()
        && (sam_params
            .iter()
            .zip(inst_params)
            .any(|(slot, specialized)| erased_slot_wider_to_top(specialized, slot))
            || erased_slot_wider_to_top(inst_ret, sam_ret))
}

/// Whether `spec_desc` erases to `Object` (or matching-depth array of `Object`) while
/// `own_desc` is a narrower reference descriptor.
fn erased_slot_wider_to_top(mut spec_desc: &str, mut own_desc: &str) -> bool {
    while let (Some(spec_elem), Some(own_elem)) =
        (spec_desc.strip_prefix('['), own_desc.strip_prefix('['))
    {
        spec_desc = spec_elem;
        own_desc = own_elem;
    }
    is_erased_top(spec_desc) && !is_erased_top(own_desc) && super::descriptor_is_reference(own_desc)
}

/// Whether the JVM erasure of `ty` is chosen by a bound, not by the type itself: a type parameter,
/// a captured type, an intersection, or a reference array of one erases through that bound,
/// which a use of the type need not widen to. Generic classes erase to their raw class independent
/// of type arguments, so reference arrays are the only compound type preserving element bounds.
fn erases_through_a_bound(ty: Ty) -> bool {
    match ty.kind() {
        TyKind::Nullable(inner)
        | TyKind::DefinitelyNotNull(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner) => erases_through_a_bound(inner),
        TyKind::TyParam(..) | TyKind::Var(..) | TyKind::Captured(..) | TyKind::Intersection(..) => {
            true
        }
        _ => ty.is_reference_array() && ty.array_read_elem().is_some_and(erases_through_a_bound),
    }
}

fn is_erased_top(descriptor: &str) -> bool {
    descriptor == "Ljava/lang/Object;"
}

/// Whether this SAM conversion's instantiated signature is not a subtype of the erased interface
/// method, so the closure must be a class (and its implementation must be visible to that class).
pub(super) fn bounded_erasure_needs_class(
    ir: &IrFile,
    impl_fn: u32,
    target: &krusty::ir::IrSamTarget,
    captures: usize,
) -> bool {
    sam_bootstrap_descriptors(ir, impl_fn, target, captures).is_ok_and(|descriptors| {
        has_bounded_erasure_mismatch(&descriptors.erased_method, &descriptors.instantiated_method)
    })
}

#[cfg(test)]
mod specialization_tests {
    use super::{has_bounded_erasure_mismatch, Ty};

    #[test]
    fn object_parameter_does_not_link_against_a_bounded_sam_slot() {
        assert!(has_bounded_erasure_mismatch(
            "(LTop;)V",
            "(Ljava/lang/Object;)V"
        ));
        assert!(has_bounded_erasure_mismatch(
            "(LTop;)LCommon;",
            "(Ljava/lang/Object;)Ljava/lang/Object;"
        ));
    }

    #[test]
    fn a_more_specific_parameter_still_links() {
        assert!(!has_bounded_erasure_mismatch(
            "(Ljava/lang/Object;Ljava/lang/Object;)I",
            "(Ljava/lang/Integer;Ljava/lang/Integer;)I"
        ));
        assert!(!has_bounded_erasure_mismatch("(LTop;)V", "(LTop;)V"));
        assert!(!has_bounded_erasure_mismatch(
            "(Ljava/lang/String;)V",
            "(Ljava/lang/String;)V"
        ));
    }

    #[test]
    fn nested_reference_arrays_preserve_bound_erasure_and_object_peeling() {
        let param = Ty::ty_param("T", Ty::obj("Left"));
        assert!(super::erases_through_a_bound(Ty::array(param)));
        assert!(super::erases_through_a_bound(Ty::array(Ty::array(param))));
        assert!(!super::erases_through_a_bound(Ty::obj_args(
            "kotlin/collections/List",
            &[param],
        )));
        assert!(super::erased_slot_wider_to_top(
            "[Ljava/lang/Object;",
            "[LRight;"
        ));
        assert!(!super::erased_slot_wider_to_top("[LLeft;", "[I"));
    }
}
