//! JVM type-safe collection barriers selected from resolved override edges.
//!
//! Common IR retains the overridden declaration identity and semantic signature. This pass records
//! one plan per bridge and one plan per same-descriptor method entry. Emission writes those plans
//! and does not select them again.

use krusty::ir::{
    Bridge, BridgeKind, CollectionBarrierCheck, CollectionBarrierParameter, CollectionBarrierPlan,
    FunId, IrFile, IrFunctionOverride,
};
use krusty::libraries::CollectionBarrier;
use krusty::types::Ty;

pub(crate) use krusty::libraries::CollectionBarrierOutcome as BarrierOutcome;

/// JVM method-entry guards for collection overrides whose erased descriptor needs no bridge.
#[derive(Default)]
pub(crate) struct MethodEntryBarriers(krusty::fx_hash::HashMap<FunId, CollectionBarrierPlan>);

impl MethodEntryBarriers {
    pub(crate) fn plan(&self, function: FunId) -> Option<&CollectionBarrierPlan> {
        self.0.get(&function)
    }
}

/// Whether a concrete method with `concrete` result stands behind an erased bridge or entry that
/// returns `erased`: the same type, or `Nothing`, which kotlinc's bridge forwards to and unboxes
/// through the `Void` it returns, as it does for `contains(T): Nothing`.
fn same_or_nothing(erased: Ty, concrete: Ty) -> bool {
    concrete == erased || concrete.non_null() == Ty::Nothing
}

fn valid_result(outcome: BarrierOutcome, erased: Ty, concrete: Ty) -> bool {
    match outcome {
        BarrierOutcome::False => erased == Ty::Boolean && same_or_nothing(erased, concrete),
        BarrierOutcome::NotFound => erased == Ty::Int && same_or_nothing(erased, concrete),
        // The returned argument is adapted to whatever the checking method returns.
        BarrierOutcome::Argument(_) => true,
        BarrierOutcome::Null => {
            krusty::jvm::method_descriptors::jvm_declared_ty(&erased).is_reference()
                && krusty::jvm::method_descriptors::jvm_declared_ty(&concrete).is_reference()
        }
    }
}

/// Whether the override's semantic type for a parameter accepts `null`: `T?`, or a type parameter
/// whose bound does (`V` under `Any?`).
fn admits_null(semantic: Ty) -> bool {
    semantic.admits_null() || semantic.upper_bound_admits_null()
}

/// The override's semantic parameter types, with an enclosing class's type parameters intact.
fn semantic_parameters(ir: &IrFile, function: FunId) -> Vec<Ty> {
    ir.member_semantic_sigs.get(&function).map_or_else(
        || ir.functions[function as usize].params.clone(),
        |(params, _)| params.clone(),
    )
}

/// Whether `bridge` requires a type-safe collection parameter check before delegating (at least
/// one checked parameter narrows an erased `Object` slot). A covariant return override whose checked
/// parameters stay erased to `Object` is an ordinary bridge without a barrier.
pub(crate) fn bridge_has_type_safe_barrier(bridge: &Bridge) -> bool {
    if bridge.kind != BridgeKind::Function {
        return false;
    }
    let Some(CollectionBarrier {
        checked_parameters,
        outcome,
        ..
    }) = bridge.collection_barrier
    else {
        return false;
    };
    if !valid_result(outcome, bridge.erased_ret, bridge.concrete_ret)
        || bridge.erased_params.len() != bridge.concrete_params.len()
    {
        return false;
    }
    // A concrete method that returns `Nothing` cannot be the erased entry of a declaration whose
    // result is a primitive: this bridge replaces it, so it carries the checks, final, even when
    // every checked parameter stays an erased `Object` (`contains(T): Nothing`). A reference
    // result (`Map.get`) stays an ordinary bridge.
    let replaces_entry = matches!(outcome, BarrierOutcome::False | BarrierOutcome::NotFound)
        && bridge.concrete_ret.non_null() == Ty::Nothing;
    !checked_parameters.iter().any(|&index| {
        let index = usize::from(index);
        index >= bridge.erased_params.len() || !bridge.erased_params[index].is_erased_top()
    }) && (replaces_entry
        || checked_parameters
            .iter()
            .any(|&index| narrow_parameter(bridge.concrete_params[usize::from(index)])))
}

/// kotlinc's special bridge tests every checked parameter (`p is T`) once any of them is narrower
/// than its erased `Object` slot: `instanceof` for a narrower one, a presence test for one that
/// erases to `Object`.
fn bridge_semantics(bridge: &Bridge, semantic: &[Ty]) -> Option<CollectionBarrierPlan> {
    if !bridge_has_type_safe_barrier(bridge) || semantic.len() != bridge.concrete_params.len() {
        return None;
    }
    let CollectionBarrier {
        checked_parameters,
        outcome,
        ..
    } = bridge.collection_barrier?;
    let parameters = checked_parameters
        .iter()
        .map(|&index| {
            let parameter = usize::from(index);
            let admits_null = admits_null(semantic[parameter]);
            let check = if narrow_parameter(bridge.concrete_params[parameter]) {
                CollectionBarrierCheck::Instance {
                    admits_null,
                    tested: semantic[parameter],
                }
            } else {
                CollectionBarrierCheck::Presence { admits_null }
            };
            CollectionBarrierParameter { parameter, check }
        })
        .collect();
    Some(CollectionBarrierPlan {
        parameters,
        outcome,
    })
}

/// A collection parameter that is narrower than the erased `Object` slot. `Nothing` occupies the
/// `java/lang/Void` slot even though it has no inhabitable reference value. Unsigned scalars are
/// value classes whose boxes carry the type-safe `instanceof` test.
fn narrow_parameter(ty: Ty) -> bool {
    !ty.is_erased_top()
        && (signed_jvm_primitive(ty)
            || ty.is_unsigned()
            || ty.is_reference()
            || ty.non_null() == Ty::Nothing)
}

fn signed_jvm_primitive(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Boolean | Ty::Byte | Ty::Short | Ty::Int | Ty::Long | Ty::Char | Ty::Float | Ty::Double
    )
}

/// An override whose checked parameters keep the erased `Object` slot gets no special bridge, so its
/// own entry rejects a `null` argument for each of them whose type excludes `null`, and returns the
/// neutral result instead of failing a parameter assertion. An unchecked parameter may have any
/// type (`getOrDefault(key: K, defaultValue: String)`).
fn method_entry_semantics(
    edge: &IrFunctionOverride,
    parameters: &[Ty],
    semantic: &[Ty],
    physical_result: Ty,
) -> Option<CollectionBarrierPlan> {
    let CollectionBarrier {
        checked_parameters,
        outcome,
        ..
    } = edge.collection_barrier?;
    if parameters.len() != edge.declared_parameters.len()
        || semantic.len() != parameters.len()
        || !checked_parameters.iter().all(|&index| {
            parameters
                .get(usize::from(index))
                .is_some_and(|parameter| parameter.is_erased_top())
        })
        || !valid_result(outcome, edge.applied_result, physical_result)
    {
        return None;
    }
    let guarded: Vec<CollectionBarrierParameter> = checked_parameters
        .iter()
        .map(|&index| usize::from(index))
        .filter(|&parameter| parameter < semantic.len() && !admits_null(semantic[parameter]))
        .map(|parameter| CollectionBarrierParameter {
            parameter,
            check: CollectionBarrierCheck::Presence { admits_null: false },
        })
        .collect();
    (!guarded.is_empty()).then_some(CollectionBarrierPlan {
        parameters: guarded,
        outcome,
    })
}

pub(crate) fn select(
    ir: &mut IrFile,
    override_results: &crate::override_results::OverrideResults,
    method_entries: &mut MethodEntryBarriers,
) {
    method_entries.0.clear();
    for (&class, edges) in &ir.function_overrides {
        for edge in edges {
            if edge.implementation_owner != class {
                continue;
            }
            let Some(function) = crate::bridges::implementation_function(ir, edge) else {
                continue;
            };
            let physical_result = override_results.physical_result(ir, function);
            let semantic = semantic_parameters(ir, function);
            let parameters = &ir.functions[function as usize].params;
            let Some(plan) = method_entry_semantics(edge, parameters, &semantic, physical_result)
            else {
                continue;
            };
            method_entries.0.insert(function, plan);
        }
    }
    let plans: Vec<Vec<Option<CollectionBarrierPlan>>> = ir
        .classes
        .iter()
        .map(|class| {
            class
                .bridges
                .iter()
                .map(|bridge| {
                    let semantic = bridge.target_function.map_or_else(
                        || bridge.concrete_params.clone(),
                        |function| semantic_parameters(ir, function),
                    );
                    bridge_semantics(bridge, &semantic)
                })
                .collect()
        })
        .collect();
    for (class, plans) in ir.classes.iter_mut().zip(plans) {
        for (bridge, barrier) in class.bridges.iter_mut().zip(plans) {
            bridge.barrier_plan = barrier;
            krusty::trace_compiler!(
                "lower",
                "collection bridge class={} name={} overridden_owner={:?} barrier={:?}",
                class.fq_name,
                bridge.name,
                bridge.overridden_owner,
                bridge.barrier_plan,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{bridge_semantics, BarrierOutcome};
    use krusty::ir::{CollectionBarrierCheck, CollectionBarrierParameter};
    use krusty::libraries::CollectionBarrier;
    use krusty::types::Ty;

    fn bridge(
        outcome: Option<BarrierOutcome>,
        params: &[Ty],
        erased_ret: Ty,
        concrete_ret: Ty,
    ) -> krusty::ir::Bridge {
        const CHECKED: [u16; 2] = [0, 1];
        krusty::ir::Bridge {
            kind: krusty::ir::BridgeKind::Function,
            target_function: None,
            overridden_owner: Some(krusty::types::type_name("example/Owner")),
            collection_barrier: outcome.map(|outcome| CollectionBarrier {
                checked_parameters: &CHECKED[..params.len()],
                outcome,
                inherited: false,
            }),
            parameters: Vec::new(),
            name: "spelling_is_not_identity".to_string(),
            erased_params: vec![Ty::obj("kotlin/Any"); params.len()],
            erased_ret,
            concrete_params: params.to_vec(),
            concrete_ret,
            target_ret: None,
            barrier_plan: None,
            special: false,
            module_name_bridge: false,
            target_name: None,
            property_implementation: None,
            suspends: false,
            forwarded_member: None,
        }
    }

    fn outcome(bridge: &krusty::ir::Bridge) -> Option<BarrierOutcome> {
        bridge_semantics(bridge, &bridge.concrete_params).map(|barrier| barrier.outcome)
    }

    #[test]
    fn narrow_collection_parameters_take_the_type_safe_barrier() {
        let boolean = Ty::Boolean;
        let any = Ty::obj("kotlin/Any");
        let string = Ty::obj("kotlin/String");
        let barrier = Some(BarrierOutcome::False);
        assert_eq!(
            outcome(&bridge(barrier, &[Ty::Int], boolean, boolean)),
            barrier
        );
        assert_eq!(
            outcome(&bridge(barrier, &[string], boolean, boolean)),
            barrier
        );
        assert!(outcome(&bridge(barrier, &[any], boolean, boolean)).is_none());
        assert!(outcome(&bridge(None, &[Ty::Int], boolean, boolean)).is_none());
        let not_found = bridge(
            Some(BarrierOutcome::NotFound),
            &[Ty::Nothing],
            Ty::Int,
            Ty::Int,
        );
        assert_eq!(
            bridge_semantics(&not_found, &not_found.concrete_params).map(|plan| plan.parameters),
            Some(vec![CollectionBarrierParameter {
                parameter: 0,
                check: CollectionBarrierCheck::Instance {
                    admits_null: false,
                    tested: Ty::Nothing,
                },
            }])
        );
        assert_eq!(
            outcome(&bridge(Some(BarrierOutcome::Null), &[Ty::Int], any, string)),
            Some(BarrierOutcome::Null)
        );
    }

    #[test]
    fn every_checked_parameter_is_tested_once_one_is_narrower() {
        let any = Ty::obj("kotlin/Any");
        let string = Ty::obj("kotlin/String");
        let checks = |params: &[Ty], semantic: &[Ty]| {
            let bridge = bridge(
                Some(BarrierOutcome::False),
                params,
                Ty::Boolean,
                Ty::Boolean,
            );
            bridge_semantics(&bridge, semantic).map(|plan| {
                plan.parameters
                    .into_iter()
                    .map(|parameter| parameter.check)
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            checks(&[string, any], &[string, Ty::nullable(any)]),
            Some(vec![
                CollectionBarrierCheck::Instance {
                    admits_null: false,
                    tested: string,
                },
                CollectionBarrierCheck::Presence { admits_null: true },
            ])
        );
        assert_eq!(
            checks(&[any, Ty::nullable(string)], &[any, Ty::nullable(string)]),
            Some(vec![
                CollectionBarrierCheck::Presence { admits_null: false },
                CollectionBarrierCheck::Instance {
                    admits_null: true,
                    tested: Ty::nullable(string),
                },
            ])
        );
        assert_eq!(checks(&[any, any], &[any, any]), None);
    }

    #[test]
    fn unsigned_collection_parameters_take_the_type_safe_barrier() {
        for unsigned in [Ty::UByte, Ty::UShort, Ty::UInt, Ty::ULong] {
            let contains = bridge(
                Some(BarrierOutcome::False),
                &[unsigned],
                Ty::Boolean,
                Ty::Boolean,
            );
            assert_eq!(
                bridge_semantics(&contains, &[unsigned]).map(|plan| plan.parameters),
                Some(vec![CollectionBarrierParameter {
                    parameter: 0,
                    check: CollectionBarrierCheck::Instance {
                        admits_null: false,
                        tested: unsigned,
                    },
                }])
            );
        }
    }

    #[test]
    fn type_safe_barrier_predicate_distinguishes_erased_top_and_nothing_returns() {
        use super::{bridge_has_type_safe_barrier, method_entry_semantics};
        let any = Ty::obj("kotlin/Any");
        let string = Ty::obj("kotlin/String");
        let int_boxed = Ty::nullable(Ty::Int);

        // Covariant `Map<Any, Int>` / `Map<Any, Nothing>` keeps erased `Object` key slots.
        assert!(!bridge_has_type_safe_barrier(&bridge(
            Some(BarrierOutcome::Null),
            &[any],
            any,
            int_boxed,
        )));
        assert!(!bridge_has_type_safe_barrier(&bridge(
            Some(BarrierOutcome::Null),
            &[any],
            Ty::nullable(any),
            Ty::nullable(Ty::Nothing),
        )));

        // Narrow key (`String`) with `Nothing?` or non-null `Nothing` result keeps its Void reference return.
        assert!(bridge_has_type_safe_barrier(&bridge(
            Some(BarrierOutcome::Null),
            &[string],
            Ty::nullable(any),
            Ty::nullable(Ty::Nothing),
        )));
        assert!(bridge_has_type_safe_barrier(&bridge(
            Some(BarrierOutcome::Null),
            &[string],
            Ty::nullable(any),
            Ty::Nothing,
        )));

        // Two-parameter `MutableMap<Any, String>.remove(key, value)` has a narrow second parameter.
        assert!(bridge_has_type_safe_barrier(&bridge(
            Some(BarrierOutcome::False),
            &[any, string],
            Ty::Boolean,
            Ty::Boolean,
        )));

        // `method_entry_semantics` accepts non-null `Ty::Nothing` returns as `Void` references.
        const KEY: [u16; 1] = [0];
        let edge = krusty::ir::IrFunctionOverride {
            implementation: krusty::fir::ResolvedFunctionOverrideTarget::Module(
                krusty::fir::CallableId::from_raw(0),
            ),
            implementation_function: None,
            implementation_owner: krusty::types::type_name("example/Map"),
            overridden: krusty::fir::ResolvedFunctionOverrideTarget::Module(
                krusty::fir::CallableId::from_raw(1),
            ),
            overridden_owner: krusty::types::type_name("kotlin/collections/Map"),
            overridden_semantic_role: None,
            collection_barrier: Some(CollectionBarrier {
                checked_parameters: &KEY,
                outcome: BarrierOutcome::Null,
                inherited: false,
            }),
            overridden_is_interface: true,
            name: "get".to_string(),
            declared_parameters: vec![any],
            declared_result: Ty::nullable(any),
            applied_parameters: vec![any],
            applied_result: Ty::Nothing,
            implementation_parameters: vec![any],
            implementation_parameter_identities: Vec::new(),
            overridden_parameter_identities: Vec::new(),
            implementation_result: Ty::Nothing,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        };
        assert_eq!(
            method_entry_semantics(&edge, &[any], &[any], Ty::Nothing).map(|plan| plan.parameters),
            Some(vec![CollectionBarrierParameter {
                parameter: 0,
                check: CollectionBarrierCheck::Presence { admits_null: false },
            }])
        );
    }
}
