//! Bridges retargeted onto the value-class carriers their targets now take and return.
//!
//! A bridge was derived from the Kotlin declarations before value classes were erased. Once the
//! pass has mangled and erased the targets, each bridge names its target's physical spelling, and
//! what crosses its boundary boxed is recorded as its JVM adapter plan.

use super::*;
use crate::bridge_adaptations::{
    BridgeAdaptations, BridgeAdapter, BridgeResultAdapter, ValueClassAdapter,
};

/// What the value-class pass has decided by the time it realizes bridges.
pub(super) struct Inputs<'a> {
    pub(super) under: &'a Under,
    /// `under` plus the value classes that only a callable signature names.
    pub(super) callable_under: &'a Under,
    /// Each mangled member by `(owner, source name, arity)`.
    pub(super) mangle_map: &'a HashMap<(TypeName, String, usize), String>,
    pub(super) suspend_sig: &'a HashSet<(Option<TypeName>, String, usize)>,
    /// Each value-class member rewritten to a static carrier function, by its stable identity:
    /// the physical name, parameters and result it now has (the wrapper of a boxed primitive
    /// override result).
    pub(super) lowered_member_targets: &'a HashMap<u32, (String, Vec<Ty>, Ty)>,
    /// The value-class members an interface entry now stands for.
    pub(super) interface_entries: &'a HashMap<u32, String>,
}

/// Retarget every bridge of `classes` onto its realized target and record its adapter plan.
pub(super) fn realize(
    classes: &mut [krusty::ir::IrClass],
    inputs: &Inputs<'_>,
    bridge_adaptations: &mut BridgeAdaptations,
) {
    let Inputs {
        under,
        callable_under,
        mangle_map,
        suspend_sig,
        lowered_member_targets,
        interface_entries,
    } = *inputs;
    // Adapter plans, collected while `ir.classes` is borrowed and published after.
    let mut adapters = Vec::new();
    for c in classes.iter_mut() {
        let owner_is_value = c.is_value;
        let owner_fq = c.fq_name();
        let owner_fq_id = c.fq_name_id();
        let naming = bridge_names::BridgeNaming {
            owner: c.fq_name,
            under: callable_under,
            suspend: suspend_sig,
        };
        for (bridge_index, b) in c.bridges.iter_mut().enumerate() {
            let bridge_index = bridge_index as u32;
            let mut adapter = BridgeAdapter::default();
            let lowered_member_target = b
                .target_function
                .and_then(|function| lowered_member_targets.get(&function))
                .cloned();
            let logical_concrete_params = b.concrete_params.clone();
            // The supertype member's own parameters, before erasure to carriers: a slot it already
            // declares as the value class receives that class's carrier, not its box.
            let logical_erased_params = b.erased_params.clone();
            let target = b.target_name.clone().unwrap_or_else(|| b.name.clone());
            let mangled_target =
                mangle_map.get(&(c.fq_name, target.clone(), b.concrete_params.len()));
            // A dependency's supertype member publishes its physical name, already mangled over its
            // declared signature (`hash-<hash>`). When the override mangles to that same name, the
            // bridge's name is final: mangling it again would append a second suffix.
            let name_is_physical = mangled_target.is_some_and(|mangled| *mangled == b.name);
            if let Some(m) = mangled_target {
                b.target_name = Some(m.clone());
            }
            let target_mentions_vc = bridge_returns::mentions_value_class(
                &b.concrete_params,
                b.concrete_ret,
                callable_under,
            );
            let bridge_mentions_vc = bridge_returns::mentions_value_class(
                &b.erased_params,
                b.erased_ret,
                callable_under,
            );
            if b.target_name.is_none() && target_mentions_vc {
                let mut mangle_params = b.concrete_params.clone();
                if mangle_params.len() == 1
                    && mangle_params[0].is_nullable()
                    && b.barrier_plan.as_ref().is_some_and(|plan| {
                        plan.parameters.iter().any(|parameter| {
                            parameter.parameter == 0
                                && matches!(
                                    parameter.check,
                                    krusty::ir::CollectionBarrierCheck::Instance {
                                        admits_null: false,
                                        ..
                                    }
                                )
                        })
                    })
                {
                    mangle_params[0] = mangle_params[0].non_null();
                }
                let mangled = vc_mangle(
                    &target,
                    &mangle_params,
                    &b.concrete_ret,
                    callable_under,
                    false,
                    suspend_sig.contains(&(
                        Some(c.fq_name),
                        target.clone(),
                        b.concrete_params.len(),
                    )) || b.suspends,
                );
                if mangled != target {
                    b.target_name = Some(mangled);
                }
            }
            krusty::trace_compiler!(
                "value_classes",
                "bridge {}::{} target={:?} concrete_ret={:?} erased_ret={:?}",
                owner_fq,
                b.name,
                b.target_name,
                b.concrete_ret,
                b.erased_ret
            );
            let concrete_ret_vc =
                bridge_parameters::carried_value_class(&b.concrete_ret, callable_under);
            let erased_ret_vc = b
                .erased_ret
                .non_null()
                .obj_internal()
                .filter(|fq_name| callable_under.contains_key(fq_name));
            // A value class's own member plans its arguments from its lowered static below; any
            // other target on the box (an inherited default's typed forwarder) takes them unboxed
            // as an ordinary class's target does.
            if (!owner_is_value || lowered_member_target.is_none()) && !bridge_mentions_vc {
                if let Some(parameters) = bridge_parameters::unbox_arguments(b, callable_under) {
                    adapter.parameters = parameters;
                }
            }
            if let Some(fq_name) = concrete_ret_vc {
                if b.target_name.is_none() {
                    b.target_name = Some(b.name.clone());
                }
                // The bridge satisfies the (mangled) SUPERTYPE method, so it takes that method's
                // mangled name: `vc_mangle` over the SUPERTYPE's declared params and return. A VC
                // param (`foo(i: Marker)`) mangles by the param; a literal-VC return (`fun bar():
                // Gx`) also mangles by the return; a generic `T` (erased `Object`) does not.
                // A bridge lives on a class (never a file class); its value-class return mangles.
                if bridge_mentions_vc && !name_is_physical {
                    naming.mangle_by_supertype(b);
                    // A supertype that mentions a value class elsewhere still declares a generic
                    // slot (`I<T>.foo(x: T): IC` for `foo(x: IC2)`): the argument arrives boxed and
                    // the target takes the carrier.
                    if !owner_is_value {
                        if let Some(parameters) =
                            bridge_parameters::unbox_arguments(b, callable_under)
                        {
                            adapter.parameters = parameters;
                        }
                    }
                }
                // A value-class PARAM erases to its underlying in both the bridge descriptor and the
                // target call (`foo-<hash>(Marker)` → `foo-<hash>(int)`). Done AFTER the mangle,
                // which keys on the un-erased param type.
                for p in b
                    .erased_params
                    .iter_mut()
                    .chain(b.concrete_params.iter_mut())
                {
                    *p = erase(p, callable_under);
                }
                // Whether the SUPERTYPE method returns the value class in its UNBOXED form — a non-null
                // literal (`fun bar(): Gx`), OR a nullable `X?` whose underlying is a non-null reference
                // (so `X?` stays UNBOXED, carrying null itself, e.g. `X(val x: Any)`). Then the bridge
                // returns the erased underlying, NO box. A nullable `X?` that BOXES (over a primitive /
                // null-capable chain, e.g. `X(val x: Any?)` → `LX;`) or a generic `T` (erased `Object`)
                // → bridge BOXES the value class back.
                let supertype_returns_vc =
                    b.erased_ret
                        .non_null()
                        .obj_internal()
                        .is_some_and(|fq_name| {
                            callable_under.contains_key(&fq_name)
                                && (!b.erased_ret.is_nullable()
                                    || !nullable_is_boxed(fq_name, callable_under))
                        });
                let concrete_carrier = erase(&b.concrete_ret, callable_under);
                // An EXTERNAL value class (`Result`) is held unboxed (`Object`) everywhere in krusty —
                // when the SUPERTYPE also carries it unboxed the bridge returns the override's already-
                // `Object` result directly, NO `box-impl`. EXCEPTION: a GENERIC boundary — the supertype
                // method returns an erased type variable (`fun performOperation(): T` → `Object`). There
                // kotlinc materializes the box (`Result.box-impl(Object)Lkotlin/Result;`) so the caller
                // observes the boxed object (its `toString`/identity), and krusty must match: the
                // bridge boxes through the classpath `box-impl`, exactly like a user value class.
                if supertype_returns_vc {
                    b.concrete_ret = concrete_carrier;
                    b.erased_ret = b.concrete_ret;
                } else {
                    adapter.result = Some(BridgeResultAdapter::Box(ValueClassAdapter::new(
                        fq_name,
                        b.concrete_ret.is_nullable(),
                    )));
                    b.concrete_ret = concrete_carrier;
                }
            } else if erased_ret_vc.is_some() {
                // A bottom/null override (`Nothing`/`Nothing?`) can implement a value-class-returning
                // member. The concrete target is not itself a value-class return, but the bridge still
                // satisfies the SUPERTYPE declaration, whose JVM name is mangled by its value-class
                // return type (`foo(): X?` -> `foo-<hash>()LX;`). Keep the target's source name and
                // publish the bridge under the mangled supertype name.
                if b.target_name.is_none() {
                    b.target_name = Some(b.name.clone());
                }
                if !name_is_physical {
                    naming.mangle_by_supertype(b);
                }
                // Its arguments cross as any other target's do: converted where the two sides
                // hold them differently, and the target takes their carriers.
                if !owner_is_value || lowered_member_target.is_none() {
                    if let Some(parameters) = bridge_parameters::unbox_arguments(b, callable_under)
                    {
                        adapter.parameters = parameters;
                    }
                }
                for p in b
                    .erased_params
                    .iter_mut()
                    .chain(b.concrete_params.iter_mut())
                {
                    *p = erase(p, callable_under);
                }
                // A suspend bridge hands the override's `Object` result on as it is: it is `null`,
                // and kotlinc returns it without converting.
                if let Some(plan) = bridge_returns::plan_unboxing(b, erased_ret_vc, callable_under)
                    .filter(|_| !b.suspends)
                {
                    adapter.result = Some(BridgeResultAdapter::Unbox(plan));
                    b.erased_ret = erase(&b.erased_ret, callable_under);
                }
            } else if bridge_mentions_vc {
                // A bridge (mangled `f-<hash>` OR same-name) delegating to a concrete method with a
                // VALUE-CLASS PARAM, where the bridge's OWN param is the erased-generic `Object`: a
                // generic supertype method (`I<Result>.foo(T)`) keeps its `foo(Object)` bridge signature,
                // but the incoming arg is a BOXED `X` (the generic call site boxes). Record each such
                // param to `checkcast` + `unbox-impl`, then erase the concrete param to its underlying for
                // the delegated call. A param already AT its underlying (bridge param not a reference —
                // a primitive-underlying value class) needs no unbox. A value class's own member plans
                // its arguments from its lowered static below.
                if !owner_is_value || lowered_member_target.is_none() {
                    if let Some(parameters) = bridge_parameters::unbox_arguments(b, callable_under)
                    {
                        adapter.parameters = parameters;
                    }
                }
                // A parameter the supertype member already declares as the value class arrives as
                // its carrier, which is also what the target takes: `f(V): T` overridden with a
                // concrete result still calls `f-<hash>(long)`.
                for parameter in &mut b.concrete_params {
                    *parameter = erase(parameter, callable_under);
                }
                // The supertype member's own value-class parameter (`put(id: Id, value: T)`) mangles
                // its name and arrives as the carrier, on a box exactly as on any other class: the
                // bridge answers to `put-<hash>(ILjava/lang/Object;)`, and only the erased `T` slot
                // is unboxed for the target.
                if name_is_physical {
                    for parameter in &mut b.erased_params {
                        *parameter = erase(parameter, callable_under);
                    }
                } else {
                    naming.answer_to_value_class_parameters(b, &target);
                }
            }
            if let Some((target_name, target_params, target_ret)) = lowered_member_target {
                let physical_params = target_params
                    .get(1..)
                    .expect("a static value-class member target must carry its receiver");
                assert_eq!(
                    logical_concrete_params.len(),
                    physical_params.len(),
                    "a value-class bridge target must preserve source parameter arity"
                );
                adapter.parameters = logical_concrete_params
                    .iter()
                    .zip(&logical_erased_params)
                    .zip(physical_params)
                    .map(|((logical, erased), physical)| {
                        logical
                            .non_null()
                            .obj_internal()
                            .filter(|classifier| {
                                under.contains_key(classifier)
                                    && is_ref(erased)
                                    && bridge_parameters::carried_value_class(
                                        erased,
                                        callable_under,
                                    ) != Some(*classifier)
                                    && physical.non_null().obj_internal() != Some(*classifier)
                            })
                            .map(|classifier| {
                                ValueClassAdapter::new(classifier, logical.is_nullable())
                            })
                    })
                    .collect();
                b.concrete_params = physical_params.to_vec();
                b.target_name = Some(target_name);
                if target_ret != b.concrete_ret {
                    b.target_ret = Some(target_ret);
                }
                // Only the entry calls the static member; any other bridge calls the entry,
                // with the member's physical parameters on the box, under its own name.
                let entry = b
                    .target_function
                    .and_then(|function| interface_entries.get(&function))
                    .filter(|_| b.kind != krusty::ir::BridgeKind::ValueClassInterfaceEntry);
                if let Some(entry) = entry {
                    b.target_name = Some(entry.clone());
                    b.forwarded_member = b.target_function.take();
                }
            }
            adapters.push(((owner_fq_id, bridge_index), adapter));
        }
    }
    bridge_adaptations.extend(adapters);
}

/// Drop bridges whose physical JVM `(name, descriptor)` matches an emitted method on the same
/// class or an earlier kept bridge, preserving internal-name bridges whose module suffix is applied
/// later and keeping each dropped bridge's adaptation ordinal aligned.
pub(super) fn retain_distinct_bridges(
    ir: &mut IrFile,
    override_results: &crate::override_results::OverrideResults,
    bridge_adaptations: &mut BridgeAdaptations,
) {
    let physical_methods: Vec<_> = ir
        .classes
        .iter()
        .map(|class| {
            class
                .methods
                .iter()
                .map(|&fid| {
                    let f = &ir.functions[fid as usize];
                    let ret = override_results.physical_result(ir, fid);
                    (f.name.clone(), ir_method_desc(&f.params, &ret))
                })
                .collect::<HashSet<_>>()
        })
        .collect();
    for (c, mut method_keys) in ir.classes.iter_mut().zip(physical_methods) {
        // A dropped bridge takes its plan with it, and a later one's plan follows its ordinal.
        // An internal-name bridge still shares the implementation's name and descriptor: the
        // module suffix is applied later. Only that bridge is kept; a duplicate whose target
        // happens to spell the same name is still dropped.
        let kept = c
            .bridges
            .iter()
            .map(|b| {
                let desc = ir_method_desc(&b.erased_params, &b.erased_ret);
                method_keys.insert((b.name.clone(), desc)) || b.module_name_bridge
            })
            .collect::<Vec<_>>();
        bridge_adaptations.retain(c.fq_name_id(), &kept);
        let mut kept = kept.into_iter();
        c.bridges
            .retain(|_| kept.next().expect("one answer per bridge"));
    }
}

#[cfg(test)]
mod tests {
    use super::retain_distinct_bridges;
    use crate::bridge_adaptations::BridgeAdaptations;
    use crate::override_results::box_scalar_override_results;
    use crate::property_realizations::PropertyRealizations;
    use krusty::backend::CheckedBackendCallables;
    use krusty::fir::{CallableId, ResolvedFunctionOverrideTarget};
    use krusty::ir::{Bridge, BridgeKind, IrClass, IrFile, IrFunction, IrFunctionOverride};
    use krusty::types::{type_name, Ty};

    fn scalar_bridge(target_function: u32, erased_ret: Ty) -> Bridge {
        Bridge {
            kind: BridgeKind::Function,
            forwarded_member: None,
            target_function: Some(target_function),
            overridden_owner: None,
            collection_barrier: None,
            parameters: Vec::new(),
            name: "foo".to_string(),
            erased_params: Vec::new(),
            erased_ret,
            concrete_params: Vec::new(),
            concrete_ret: Ty::Int,
            target_ret: None,
            barrier_plan: None,
            special: false,
            module_name_bridge: false,
            target_name: None,
            property_implementation: None,
            suspends: false,
        }
    }

    #[test]
    fn boxed_scalar_override_keeps_primitive_supertype_bridge() {
        let mut ir = IrFile::default();
        let owner = type_name("test/PrimImpl");
        let boxed_fn = ir.add_fun(IrFunction {
            name: "foo".to_string(),
            params: Vec::new(),
            ret: Ty::Int,
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner),
            param_checks: Vec::new(),
        });
        let unboxed_fn = ir.add_fun(IrFunction {
            name: "foo".to_string(),
            params: vec![Ty::Int],
            ret: Ty::Int,
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner),
            param_checks: Vec::new(),
        });
        let mut class = IrClass::synthetic(owner);
        class.is_source_declared = true;
        class.methods.push(boxed_fn);
        class.methods.push(unboxed_fn);
        class
            .bridges
            .push(scalar_bridge(boxed_fn, Ty::nullable(Ty::obj("kotlin/Any"))));
        class.bridges.push(scalar_bridge(boxed_fn, Ty::Int));
        let mut duplicate = scalar_bridge(unboxed_fn, Ty::Int);
        duplicate.erased_params = vec![Ty::Int];
        class.bridges.push(duplicate);
        ir.add_class(class);

        ir.function_overrides.insert(
            owner,
            vec![IrFunctionOverride {
                implementation: ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(1)),
                implementation_function: Some(boxed_fn),
                implementation_owner: owner,
                overridden: ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(2)),
                overridden_owner: type_name("test/IAny"),
                overridden_semantic_role: None,
                collection_barrier: None,
                overridden_is_interface: true,
                name: "foo".into(),
                declared_parameters: Vec::new(),
                declared_result: Ty::obj("kotlin/Any"),
                applied_parameters: Vec::new(),
                applied_result: Ty::obj("kotlin/Any"),
                implementation_parameters: Vec::new(),
                implementation_parameter_identities: Vec::new(),
                overridden_parameter_identities: Vec::new(),
                implementation_result: Ty::Int,
                suspend: false,
                has_kotlin_superclass_override: false,
                depth: 1,
            }],
        );

        let override_results = box_scalar_override_results(
            &ir,
            &CheckedBackendCallables::default(),
            &PropertyRealizations::default(),
        )
        .expect("override results");
        assert!(override_results.boxes(boxed_fn));
        assert!(!override_results.boxes(unboxed_fn));

        let mut adaptations = BridgeAdaptations::default();
        retain_distinct_bridges(&mut ir, &override_results, &mut adaptations);

        let kept: Vec<_> = ir.classes[0]
            .bridges
            .iter()
            .map(|bridge| (bridge.erased_params.len(), bridge.erased_ret))
            .collect();
        assert_eq!(
            kept,
            vec![(0, Ty::nullable(Ty::obj("kotlin/Any"))), (0, Ty::Int)]
        );
    }
}
