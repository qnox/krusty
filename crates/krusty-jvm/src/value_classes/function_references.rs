//! What a function REFERENCE's carrier calls and reflects when a value class stands in its
//! signature.
//!
//! A carrier has two signatures: the public `FunctionN.invoke(Object…)Object` shape stays
//! logical, while the call to the selected target follows JVM value-class erasure and mangling.
//! The target was selected and recorded when the carrier was realized; this pass derives its
//! physical name, descriptor and box/unbox adapters from those recorded facts.

use super::*;

pub(super) fn realize(
    ir: &mut IrFile,
    orig_params: &[Vec<Ty>],
    under: &Under,
    callable_under: &Under,
    renamed_functions: &HashSet<u32>,
    keeps_source_names: &HashSet<u32>,
) {
    let private_constructors = super::hidden_constructors::merely_private_signatures(ir);
    let declarations = &ir.checked_callable_functions;
    // A reference reflects its declaration under the name that declaration has.
    let keeps_source_name = |reference: &krusty::ir::FuncRef| {
        reference
            .module_target
            .and_then(|target| declarations.get(&target))
            .is_some_and(|function| keeps_source_names.contains(function))
    };
    for c in &mut ir.classes {
        let owner_fq = c.fq_name();
        if let Some(lambda) = &mut c.lambda {
            let invoke_params = orig_params
                .get(lambda.invoke as usize)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            complete_lambda_bridge(lambda, invoke_params, callable_under, renamed_functions);
            // A fun interface conversion fused with its reference reflects that reference as its
            // delegate, which is realized as a reference class's own is. Capture pre-erasure value-class
            // bound fields before `c.fields` erasure replaces non-native value-class types with carriers.
            if let Some(delegate) = &mut lambda.function_delegate {
                delegate.bound_field_boxes = c
                    .fields
                    .iter()
                    .map(|field| {
                        let occurrence =
                            super::member_names::value_class_bound_occurrence(field.ty, under);
                        super::bridge_parameters::carried_value_class(&occurrence, under).map(
                            |value_class| krusty::ir::lambda_classes::DelegateBoundValueClass {
                                value_class,
                                nullable: occurrence.is_nullable(),
                            },
                        )
                    })
                    .collect();
                let keeps = keeps_source_name(&delegate.reference);
                realize_reference(
                    &mut delegate.reference,
                    &ir.functions,
                    &owner_fq,
                    callable_under,
                    renamed_functions,
                    &private_constructors,
                    keeps,
                );
            }
            continue;
        }
        let Some(fr) = &mut c.func_ref else {
            continue;
        };
        let keeps = keeps_source_name(fr);
        realize_reference(
            fr,
            &ir.functions,
            &owner_fq,
            callable_under,
            renamed_functions,
            &private_constructors,
            keeps,
        );
    }
}

/// Realize the value-class representation of one function reference: its reflected name and
/// signature, and the unboxing and boxing its `invoke` performs.
fn realize_reference(
    fr: &mut krusty::ir::FuncRef,
    functions: &[krusty::ir::IrFunction],
    owner_fq: &str,
    callable_under: &Under,
    renamed_functions: &HashSet<u32>,
    private_constructors: &HashSet<(TypeName, Vec<Ty>)>,
    keeps_source_name: bool,
) {
    // The carrier calls an exact generated common-IR adapter. Its signature has already gone
    // through the function erasure/boxing pass, so reuse that physical ABI verbatim instead of
    // independently erasing the adapter's logical function type.
    let local_target = fr.local_target.map(|target| {
        let function = &functions[target as usize];
        (function.name.clone(), function.params.clone(), function.ret)
    });
    let first_call_arg = match fr.dispatch {
        krusty::ir::FrDispatch::VirtualUnbound => 1usize,
        _ => usize::from(fr.reflection_receiver_parameter),
    };
    // The lowerer records the already-selected callable's exact target signature. Do not rebuild it
    // from `(owner, name, arity)`: overloads with equal arity are deliberately indistinguishable by
    // that key, and whichever declaration was visited last would corrupt every other reference.
    let target_decl_params = fr
        .reflection_target_param_tys
        .clone()
        .unwrap_or_else(|| fr.target_param_tys[first_call_arg..].to_vec());
    // A value class's constructor is realized as its static `constructor-impl`, which returns
    // the constructed value's carrier; kotlinc reflects it so and boxes what `invoke` returns.
    let value_class_constructor =
        matches!(fr.reflected, krusty::ir::ReflectedCallable::Constructor)
            .then_some(fr.owner_class)
            .flatten()
            .filter(|owner| callable_under.contains_key(owner));
    if let Some(owner) = value_class_constructor {
        fr.reflection_target_ret_ty = Some(Ty::obj_name(owner));
    }
    let target_decl_ret = fr.reflection_target_ret_ty.unwrap_or(fr.target_ret_ty);
    // A bound extension reference on a value-class receiver (`Z(42)::test`) targets a facade
    // static whose leading parameter is that receiver; the emitter unboxes it at `invoke`.
    let staticbound = matches!(fr.dispatch, krusty::ir::FrDispatch::StaticBound);
    let reflection_base = fr.reflection_name.as_deref().unwrap_or(&fr.fn_name);
    // How the reflected name is realized follows from what was selected, never from its
    // spelling. A source declaration's JVM name derives from its semantic signature: a
    // value-class member is reflected as its static implementation over the carrier
    // (`name-impl`, or its hash-mangled name) taking the receiver first. A constructor stays
    // `<init>`, reached through kotlinc's `DefaultConstructorMarker` accessor when it declares a
    // value-class parameter. A dependency declaration keeps the name and signature its provider
    // published.
    let mangled_reflection_name = match fr.reflected {
        krusty::ir::ReflectedCallable::Source => match fr
            .owner_class
            .filter(|owner| callable_under.contains_key(owner))
        {
            Some(owner) => {
                if let Some(parameters) = &mut fr.reflection_target_param_tys {
                    parameters.insert(0, Ty::obj_name(owner));
                }
                vc_member_impl_name(
                    reflection_base,
                    &target_decl_params,
                    &target_decl_ret,
                    callable_under,
                    fr.declaration_suspend,
                )
            }
            None if keeps_source_name => reflection_base.to_string(),
            None => vc_mangle(
                reflection_base,
                &target_decl_params,
                &target_decl_ret,
                callable_under,
                // A top-level declaration lives on its file facade, which the reference's
                // top-level flag records.
                fr.flags & 1 != 0,
                fr.declaration_suspend,
            ),
        },
        krusty::ir::ReflectedCallable::Constructor if value_class_constructor.is_some() => {
            "constructor-impl".to_string()
        }
        // A local function is reflected by its lifted name, final only at emission.
        krusty::ir::ReflectedCallable::Constructor
        | krusty::ir::ReflectedCallable::Physical
        | krusty::ir::ReflectedCallable::LocalFunction(_) => reflection_base.to_string(),
    };
    let hidden_constructor = matches!(fr.reflected, krusty::ir::ReflectedCallable::Constructor)
        && fr
            .owner_class
            .is_some_and(|owner| !callable_under.contains_key(&owner))
        && target_decl_params.iter().any(|parameter| {
            parameter
                .non_null()
                .obj_internal()
                .is_some_and(|fq| callable_under.contains_key(&fq))
        })
        && !fr.owner_class.is_some_and(|owner| {
            private_constructors.contains(&(owner, target_decl_params.clone()))
        });
    fr.reflection_name = (mangled_reflection_name != fr.fn_name).then_some(mangled_reflection_name);
    if let Some((name, _, _)) = &local_target {
        fr.call_name = name.clone();
    }
    // Preserve classpath erasure already recorded in the target shape.
    let erase_src = fr.target_param_tys.clone();
    let erase_ret = fr.target_ret_ty;
    // A StaticBound receiver that is a VALUE CLASS is captured boxed (`Object`) but the mangled target
    // takes the erased underlying — record it so the emitter unboxes the receiver at `invoke`.
    if staticbound {
        fr.staticbound_recv_unbox = erase_src
            .get(fr.field_capture_count as usize)
            .and_then(|t| t.non_null().obj_internal())
            .filter(|fq| callable_under.contains_key(fq));
    }
    // A value bound for a leading context parameter is stored boxed in `boundContextArguments`;
    // a value-class context the mangled target takes as its underlying is unboxed at `invoke`.
    fr.bound_context_unbox = erase_src
        .iter()
        .take(fr.bound_contexts as usize)
        .map(|parameter| {
            // The declared parameter's own physical form decides: a nullable value class over a
            // scalar stays boxed, exactly as the mangled target's parameter does.
            let value_class = parameter
                .non_null()
                .obj_internal()
                .filter(|fq| callable_under.contains_key(fq))?;
            (erase(parameter, callable_under) != *parameter).then_some(
                krusty::ir::BoundContextUnbox {
                    value_class,
                    nullable: parameter.is_nullable(),
                },
            )
        })
        .collect();
    if let Some((_, parameters, result)) = local_target {
        fr.target_param_tys = parameters;
        fr.target_ret_ty = result;
    } else {
        fr.target_param_tys = erase_src.iter().map(|t| erase(t, callable_under)).collect();
        fr.target_ret_ty = erase(&erase_ret, callable_under);
    }
    if let Some(parameters) = &mut fr.reflection_target_param_tys {
        for parameter in parameters {
            *parameter = erase(parameter, callable_under);
        }
    }
    if let Some(result) = &mut fr.reflection_target_ret_ty {
        *result = erase(result, callable_under);
    }
    if hidden_constructor {
        if let Some(parameters) = &mut fr.reflection_target_param_tys {
            parameters.push(Ty::obj("kotlin/jvm/internal/DefaultConstructorMarker"));
        }
    }
    let target_offset = usize::from(staticbound);
    fr.unbox_params = fr
        .param_tys
        .iter()
        .enumerate()
        .map(|(i, logical)| {
            let target = fr.target_param_tys.get(i + target_offset)?;
            // A primitive-array value class keeps its semantic name through erasure
            // (`UIntArray`), yet the selected callable takes its carrier (`int[]`).
            let target =
                &super::representation::carrier_slot(*target, callable_under).unwrap_or(*target);
            let fq = logical.non_null().obj_internal()?;
            // `FunctionN.invoke` always receives the logical value as an Object. Adapt it to
            // the selected callable's *physical* parameter, not merely to a type with different
            // nullability. In particular, `Value` passed to `fun f(Value?)` stays the boxed
            // `Value`: the nullable primitive-backed value class is itself the target JVM
            // reference. Unboxing it would call `f(int)` although only `f(Value)` exists.
            (callable_under.contains_key(&fq)
                && logical != target
                && target.non_null().obj_internal() != Some(fq))
            .then_some(fq)
        })
        .collect();
    fr.unbox_param_nullable = fr
        .param_tys
        .iter()
        // Null-preserving unboxing depends on what `FunctionN.invoke` may receive. An
        // adapted reference can narrow a nullable declaration parameter to a non-null
        // function parameter; using the declaration's nullability then fabricates a null
        // branch for a primitive target slot and produces an impossible stack-map join.
        .map(|parameter| parameter.is_nullable())
        .collect();
    // The same physical slot decides the result: a `UIntArray` result leaves the target as
    // its `int[]` carrier and is boxed for `FunctionN.invoke`'s `Object`.
    let target_ret = super::representation::carrier_slot(fr.target_ret_ty, callable_under)
        .unwrap_or(fr.target_ret_ty);
    fr.box_ret = fr.ret_ty.non_null().obj_internal().and_then(|fq| {
        (callable_under.contains_key(&fq)
            && target_decl_ret.non_null().obj_internal() == Some(fq)
            && fr.ret_ty != target_ret)
            .then_some(fq)
    });
    fr.invoke_renamed = fr
        .invoke
        .is_some_and(|invoke| renamed_functions.contains(&invoke));
    krusty::trace_compiler!(
        "value_classes",
        "func_ref {} call_name={} ret_ty={:?} target_ret={:?} box_ret={:?}",
        owner_fq,
        fr.call_name,
        fr.ret_ty,
        fr.target_ret_ty,
        fr.box_ret
    );
}

/// A lambda class's `invoke` takes and returns each value class as its carrier, erased as any
/// function's signature is; its bridge unboxes each such argument and boxes such a result. A
/// nullable value class the JVM keeps boxed passes through as it is.
fn complete_lambda_bridge(
    lambda: &mut krusty::ir::IrLambdaClass,
    invoke_params: &[Ty],
    callable_under: &Under,
    renamed_functions: &HashSet<u32>,
) {
    let bridge = &mut lambda.bridge;
    bridge.unbox_params = bridge
        .param_tys
        .iter()
        .map(|parameter| super::bridge_parameters::carried_value_class(parameter, callable_under))
        .collect();
    // A Java value's flexible `V!` reaches `invoke` as it does `V?`: kotlinc unboxes it null-guarded.
    // An explicitly typed lambda parameter (`x: Id`) carries its non-null declaration type on
    // `lambda.invoke` even when the SAM interface slot is flexible, so its bridge unboxes directly.
    bridge.unbox_param_nullable = bridge
        .param_tys
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let parameter = invoke_params.get(index).unwrap_or(parameter);
            parameter.is_nullable() || matches!(parameter.kind(), TyKind::PlatformNullable(_))
        })
        .collect();
    bridge.box_ret = super::bridge_parameters::carried_value_class(&bridge.ret_ty, callable_under);
    bridge.invoke_renamed = renamed_functions.contains(&lambda.invoke);
}
