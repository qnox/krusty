use super::*;
use crate::types::TyKind;

#[test]
fn a_single_generic_lower_bound_keeps_platform_flexibility() {
    let flexible = Ty::platform_nullable(Ty::obj_args(
        "kotlin/collections/MutableMap",
        &[Ty::String, Ty::obj("kotlin/Any")],
    ));
    assert_eq!(
        merge_inferred_lower_bounds_from_symbols(&crate::libraries::EmptySymbolSource, &[flexible],),
        flexible
    );
}

#[test]
fn a_type_parameter_is_not_rebound_to_its_own_definitely_non_null_face() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let formal = Ty::ty_param("scope-a:R", any);
    let same_face = formal.contributed_through_nullable_formal();
    let different_face = Ty::ty_param("scope-b:R", any).contributed_through_nullable_formal();

    assert!(matches!(same_face.kind(), TyKind::DefinitelyNotNull(_)));
    let mut same_identity = GSigBinds::default();
    unify_inferred_ty(formal, same_face, &mut same_identity);
    assert!(same_identity.is_empty());

    let mut different_identity = GSigBinds::default();
    unify_inferred_ty(formal, different_face, &mut different_identity);
    assert_eq!(different_identity.get("scope-a:R"), Some(&different_face));
}

#[test]
fn provisional_error_result_does_not_bind_a_generic_formal() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let t = Ty::ty_param("T", any);
    let r = Ty::ty_param("R", any);
    let declared = Ty::fun(vec![t], r);
    let provisional = Ty::fun(vec![Ty::String], Ty::Error);

    let mut ordinary = GSigBinds::default();
    unify_ty(declared, provisional, &mut ordinary);
    assert_eq!(ordinary.get("T"), Some(&Ty::String));
    assert!(!ordinary.contains_key("R"));

    let mut inferred = GSigBinds::default();
    unify_inferred_ty(declared, provisional, &mut inferred);
    assert_eq!(inferred.get("T"), Some(&Ty::String));
    assert!(!inferred.contains_key("R"));

    let signature = GenericSig {
        formals: vec![
            crate::types::TyParamName::new("T"),
            crate::types::TyParamName::new("R"),
        ],
        formal_bounds: vec![vec![], vec![]],
        receiver: None,
        params: vec![declared],
        ret: r,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let constrained = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, provisional, false)],
        None,
    );
    assert!(!constrained.bindings.contains_key("R"));
    assert!(constrained
        .bindings
        .values()
        .all(|binding| !binding.mentions_error()));
}

#[test]
fn typed_function_input_supplies_tightest_contravariant_binding() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let formal = Ty::ty_param("T", any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![Ty::fun(vec![formal], Ty::Unit)],
        ret: Ty::obj_args("test/C", &[formal]),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let bindings = infer_generic_call_bindings_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, Ty::fun(vec![Ty::String], Ty::Unit), false)],
        None,
    );

    assert_eq!(bindings.get("T"), Some(&Ty::String));
}

#[test]
fn dependent_applied_bounds_wait_for_complete_call_bindings() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let a = Ty::ty_param("callee:A", any);
    let bound = Ty::obj_args("test/Marker", &[a]);
    let b = Ty::ty_param("callee:B", bound);
    let signature = GenericSig {
        formals: vec!["callee:A".into(), "callee:B".into()],
        formal_bounds: vec![vec![any], vec![bound]],
        receiver: None,
        params: vec![b],
        ret: Ty::obj_args("test/Pair", &[a, b]),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let actual = Ty::obj_args("test/Marker", &[Ty::Int]);
    let source = crate::libraries::EmptySymbolSource;
    let inferred = infer_generic_call_constraints_from_symbols(
        &source,
        &signature,
        [(0, actual, false)],
        None,
    );
    assert_eq!(inferred.bound_violation, None);
    assert_eq!(inferred.bindings.get("callee:B"), Some(&actual));
    // `B <: Marker<A>` with `B := Marker<Int>` is itself evidence for `A`.
    assert_eq!(inferred.bindings.get("callee:A"), Some(&Ty::Int));
    let mut completed = inferred.bindings;
    completed.insert("callee:A".into(), Ty::Int);
    assert_eq!(
        generic_binding_bound_violation(&signature, &completed, |actual, bound| {
            resolution_subtype(&source, actual, bound)
        }),
        None,
    );
    completed.insert("callee:A".into(), Ty::String);
    assert_eq!(
        generic_binding_bound_violation(&signature, &completed, |actual, bound| {
            resolution_subtype(&source, actual, bound)
        }),
        Some((Ty::obj_args("test/Marker", &[Ty::String]), actual)),
    );
}

/// `<T : Any, E : Key<T>?, V : T?> match(key: Expr<E>, value: Expr<V>)`.
fn keyed_match_signature() -> GenericSig {
    let any = Ty::obj("kotlin/Any");
    let t = Ty::ty_param("callee:T", any);
    let key_bound = Ty::nullable(Ty::obj_args("test/Key", &[t]));
    let e = Ty::ty_param("callee:E", key_bound);
    let v = Ty::ty_param("callee:V", Ty::nullable(t));
    GenericSig {
        formals: vec!["callee:T".into(), "callee:E".into(), "callee:V".into()],
        formal_bounds: vec![vec![any], vec![key_bound], vec![Ty::nullable(t)]],
        receiver: None,
        params: vec![
            Ty::obj_args("test/Expr", &[e]),
            Ty::obj_args("test/Expr", &[v]),
        ],
        ret: Ty::Unit,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    }
}

#[test]
fn a_classifier_bound_constrains_the_formal_it_mentions() {
    let signature = keyed_match_signature();
    let caller_t = Ty::ty_param("caller:T", Ty::obj("kotlin/Any"));
    let caller_v = Ty::ty_param("caller:V", Ty::nullable(caller_t));
    let key = Ty::obj_args("test/Key", &[caller_t]);
    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [
            (0, Ty::obj_args("test/Expr", &[key]), false),
            (1, Ty::obj_args("test/Expr", &[caller_v]), false),
        ],
        None,
    );
    assert_eq!(inferred.bound_violations, Vec::new());
    assert_eq!(inferred.bindings.get("callee:E"), Some(&key));
    assert_eq!(inferred.bindings.get("callee:V"), Some(&caller_v));
    assert_eq!(inferred.bindings.get("callee:T"), Some(&caller_t));
}

#[test]
fn a_caller_variable_reaches_a_classifier_bound_through_its_own_bound() {
    let signature = keyed_match_signature();
    let caller_t = Ty::ty_param("caller:T", Ty::obj("kotlin/Any"));
    let caller_v = Ty::ty_param("caller:V", Ty::nullable(caller_t));
    let caller_e = Ty::ty_param(
        "caller:E",
        Ty::nullable(Ty::obj_args("test/Key", &[caller_t])),
    );
    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [
            (0, Ty::obj_args("test/Expr", &[caller_e]), false),
            (1, Ty::obj_args("test/Expr", &[caller_v]), false),
        ],
        None,
    );
    assert_eq!(inferred.bound_violations, Vec::new());
    assert_eq!(inferred.bindings.get("callee:E"), Some(&caller_e));
    assert_eq!(inferred.bindings.get("callee:T"), Some(&caller_t));
}

#[test]
fn a_caller_owned_variable_does_not_defer_a_definite_bound_violation() {
    let outer = Ty::ty_param("caller:A", Ty::Int);
    let bound = Ty::obj_args("test/Marker", &[outer]);
    let formal = Ty::ty_param("callee:B", bound);
    let signature = GenericSig {
        formals: vec!["callee:B".into()],
        formal_bounds: vec![vec![bound]],
        receiver: None,
        params: vec![formal],
        ret: formal,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let actual = Ty::obj_args("test/Marker", &[Ty::String]);
    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, actual, false)],
        None,
    );
    assert_eq!(
        inferred.bound_violation,
        Some(GenericBoundViolation {
            argument: 0,
            expected: bound,
            actual,
            formal: 0,
            uninferred: true,
        })
    );
}

fn bound_waits(actual: Ty, bound: Ty, enclosing: &str, admits: impl FnMut(Ty, Ty) -> bool) -> bool {
    let formal = Ty::ty_param("callee:C", bound);
    let signature = GenericSig {
        formals: vec!["callee:C".into()],
        formal_bounds: vec![vec![bound]],
        receiver: None,
        params: vec![formal],
        ret: formal,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let mut bindings = GSigBinds::default();
    bindings.insert(crate::types::TyParamName::new("callee:C"), actual);
    generic_bound_failures_wait_on(
        &signature,
        &bindings,
        &[crate::types::TyParamName::new(enclosing)],
        admits,
    )
}

fn same_type(actual: Ty, bound: Ty) -> bool {
    actual == bound
}

#[test]
fn an_enclosing_variable_does_not_defer_a_classifier_mismatch() {
    let element = Ty::ty_param("caller:E", Ty::nullable(Ty::obj("kotlin/Any")));
    let set = Ty::obj_args("kotlin/collections/MutableSet", &[element]);
    assert!(!bound_waits(
        set,
        Ty::obj("kotlin/Number"),
        "caller:E",
        same_type
    ));
}

#[test]
fn an_enclosing_variable_does_not_defer_a_nullability_mismatch() {
    let element = Ty::ty_param("caller:E", Ty::nullable(Ty::obj("kotlin/Any")));
    let set = Ty::nullable(Ty::obj_args("kotlin/collections/MutableSet", &[element]));
    let bound = Ty::obj_args("kotlin/collections/MutableSet", &[Ty::String]);
    assert!(!bound_waits(set, bound, "caller:E", same_type));
}

#[test]
fn an_enclosing_variable_defers_a_bound_it_can_satisfy() {
    let element = Ty::ty_param("caller:E", Ty::nullable(Ty::obj("kotlin/Any")));
    let actual = Ty::obj_args("test/Box", &[element]);
    let bound = Ty::obj_args("test/Box", &[Ty::String]);
    assert!(bound_waits(actual, bound, "caller:E", same_type));
}

#[test]
fn an_enclosing_variables_upper_bound_keeps_an_impossible_instantiation_rejected() {
    let element = Ty::ty_param("caller:E", Ty::Int);
    let actual = Ty::obj_args("test/Box", &[element]);
    let bound = Ty::obj_args("test/Box", &[Ty::String]);
    assert!(!bound_waits(actual, bound, "caller:E", same_type));
}

#[test]
fn a_builder_element_defers_a_collection_bound_it_can_meet() {
    let element = Ty::ty_param("caller:E", Ty::nullable(Ty::obj("kotlin/Any")));
    let actual = Ty::obj_args("kotlin/collections/MutableSet", &[element]);
    let bound = Ty::obj_args(
        "kotlin/collections/MutableCollection",
        &[Ty::in_projection(Ty::String)],
    );
    let admits = |actual: Ty, bound: Ty| {
        let Some(&actual_argument) = actual.type_args().first() else {
            return false;
        };
        let Some(&bound_argument) = bound.type_args().first() else {
            return false;
        };
        actual_argument
            .projection_inner()
            .unwrap_or(actual_argument)
            == bound_argument.projection_inner().unwrap_or(bound_argument)
    };
    assert!(bound_waits(actual, bound, "caller:E", admits));
}

#[test]
fn an_open_dependent_bound_does_not_hide_a_concrete_bound_violation() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let a = Ty::ty_param("callee:A", any);
    let dependent = Ty::obj_args("test/Marker", &[a]);
    let b = Ty::ty_param("callee:B", Ty::Int);
    let signature = GenericSig {
        formals: vec!["callee:A".into(), "callee:B".into()],
        formal_bounds: vec![vec![any], vec![dependent, Ty::Int]],
        receiver: None,
        params: vec![b],
        ret: b,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, Ty::String, false)],
        None,
    );
    assert_eq!(
        inferred.bound_violation,
        Some(GenericBoundViolation {
            argument: 0,
            expected: Ty::Int,
            actual: Ty::String,
            formal: 1,
            uninferred: true,
        })
    );
}

#[test]
fn bound_violation_retains_the_prior_valid_argument_solution() {
    let formal = Ty::ty_param("T", Ty::Int);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![Ty::Int]],
        receiver: None,
        params: vec![formal, formal],
        ret: Ty::obj_args("test/C", &[formal]),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, Ty::Int, false), (1, Ty::String, false)],
        None,
    );

    assert_eq!(
        inferred.bound_violation,
        Some(GenericBoundViolation {
            argument: 1,
            expected: Ty::Int,
            actual: Ty::String,
            formal: 0,
            uninferred: false,
        })
    );
}

#[test]
fn selected_bindings_publish_formals_implied_by_dependent_bounds() {
    let c = Ty::obj("sample/C");
    let t1 = Ty::ty_param("T1", c);
    let t2 = Ty::ty_param("T2", t1);
    let signature = GenericSig {
        formals: vec![
            crate::types::TyParamName::new("T1"),
            crate::types::TyParamName::new("T2"),
        ],
        formal_bounds: vec![vec![c], vec![t1]],
        receiver: None,
        params: vec![t2],
        ret: Ty::Unit,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let mut bindings = GSigBinds::default();

    merge_generic_bindings_from(
        None,
        &signature,
        0,
        &mut bindings,
        GSigBinds::from_iter([("T2".into(), c)]),
    );

    assert_eq!(bindings.get("T1"), Some(&c));
    assert_eq!(bindings.get("T2"), Some(&c));
}

#[test]
fn argument_merge_completes_dependent_formal_before_intersection_bounds() {
    let uint = Ty::obj("kotlin/UInt");
    let comparable_uint = Ty::obj_args("kotlin/Comparable", &[uint]);
    let x = Ty::ty_param("X", comparable_uint);
    let t = Ty::ty_param("T", x);
    let signature = GenericSig {
        formals: vec![
            crate::types::TyParamName::new("T"),
            crate::types::TyParamName::new("X"),
        ],
        formal_bounds: vec![vec![x], vec![comparable_uint, uint]],
        receiver: None,
        params: vec![t],
        ret: Ty::Boolean,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let mut bindings = GSigBinds::default();

    merge_call_argument_bindings(
        &crate::libraries::EmptySymbolSource,
        &signature,
        0,
        &GSigBinds::default(),
        &mut bindings,
        GSigBinds::from_iter([("T".into(), uint)]),
    );

    assert_eq!(bindings.get("T"), Some(&uint));
    assert_eq!(bindings.get("X"), Some(&uint));
}

#[test]
fn postponed_platform_argument_preserves_an_expected_non_null_binding() {
    let any = Ty::platform_nullable(Ty::obj("kotlin/Any"));
    let r = Ty::ty_param("R", any);
    let list = Ty::obj_args("kotlin/collections/MutableList", &[Ty::String]);
    let flexible_list = Ty::platform_nullable(list);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("R")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![r],
        ret: Ty::platform_nullable(r),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    // The expected call result contextualizes R before a postponed Java producer contributes its
    // flexible result. Joining those two faces must retain the declaration's platform interval;
    // rigid nullable would reject the very non-null expectation that selected this call.
    let mut bindings = GSigBinds::from_iter([("R".into(), list)]);

    merge_call_argument_bindings(
        &crate::libraries::EmptySymbolSource,
        &signature,
        0,
        &GSigBinds::default(),
        &mut bindings,
        GSigBinds::from_iter([("R".into(), flexible_list)]),
    );

    assert_eq!(bindings.get("R"), Some(&flexible_list));
    assert_eq!(
        instantiate_signature_result(
            &crate::libraries::EmptySymbolSource,
            &signature,
            &bindings,
            UnboundSpecialization::Preserve,
        ),
        flexible_list,
    );
}

#[test]
fn projected_receiver_binding_can_widen_to_a_nullable_argument_constraint() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let k = Ty::ty_param("K", any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("K")],
        formal_bounds: vec![vec![]],
        receiver: Some(Ty::out_projection(k)),
        params: vec![k],
        ret: k,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let receiver_bindings = GSigBinds::from_iter([("K".into(), Ty::String)]);
    let mut bindings = receiver_bindings.clone();

    assert_eq!(
        formal_variance_in_type(
            &crate::libraries::EmptySymbolSource,
            Ty::obj_args("sample/Box", &[Ty::out_projection(k)]),
            "K",
        ),
        Some(crate::types::TypeVariance::Out),
    );

    merge_call_argument_bindings(
        &crate::libraries::EmptySymbolSource,
        &signature,
        0,
        &receiver_bindings,
        &mut bindings,
        GSigBinds::from_iter([("K".into(), Ty::nullable(Ty::String))]),
    );

    assert_eq!(bindings.get("K"), Some(&Ty::nullable(Ty::String)));
}

#[test]
fn partially_specified_type_arguments_fix_only_written_positions() {
    let k = Ty::ty_param("K", Ty::nullable(Ty::obj("kotlin/Any")));
    let t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
    let signature = GenericSig {
        formals: vec![
            crate::types::TyParamName::new("K"),
            crate::types::TyParamName::new("T"),
        ],
        formal_bounds: vec![vec![], vec![]],
        receiver: None,
        params: vec![Ty::fun(vec![k], t)],
        ret: Ty::obj_args("kotlin/Pair", &[k, t]),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let written_then_hole = [Ty::Int, Ty::Error];
    let mut bindings = seeded_gsig_binds(&signature, &written_then_hole);
    merge_generic_bindings(
        &signature,
        written_then_hole.as_slice(),
        &mut bindings,
        GSigBinds::from_iter([("K".into(), Ty::String), ("T".into(), Ty::Float)]),
    );
    assert_eq!(bindings.get("K"), Some(&Ty::Int));
    assert_eq!(bindings.get("T"), Some(&Ty::Float));

    let hole_then_written = [Ty::Error, Ty::String];
    let mut bindings = seeded_gsig_binds(&signature, &hole_then_written);
    merge_generic_bindings(
        &signature,
        hole_then_written.as_slice(),
        &mut bindings,
        GSigBinds::from_iter([("K".into(), Ty::Int), ("T".into(), Ty::Float)]),
    );
    assert_eq!(bindings.get("K"), Some(&Ty::Int));
    assert_eq!(bindings.get("T"), Some(&Ty::String));
}

#[test]
fn constructor_result_inference_ignores_trailing_captured_arguments() {
    let owner = crate::types::type_name("sample/Outer$Inner");
    let formals = vec!["Own".to_string()];
    let expected = Ty::obj_args_name(owner, &[Ty::String, Ty::Int]);
    let mut bindings = GSigBinds::default();

    constrain_constructor_result(owner, &formals, Some(expected), &mut bindings);

    assert_eq!(bindings.get("Own"), Some(&Ty::String));
}

#[test]
fn constructor_result_seed_preserves_enclosing_declaration_type_variables() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let owner = crate::types::type_name("sample/State");
    let formals = vec!["class:S".to_string(), "class:A".to_string()];
    let caller_s = Ty::ty_param("class:S", any);
    let method_b = Ty::ty_param("method:B", any);
    let expected = Ty::obj_args_name(owner, &[caller_s, method_b]);
    let mut bindings = GSigBinds::default();

    seed_unbound_constructor_result_from_symbols(
        &crate::libraries::EmptySymbolSource,
        owner,
        &formals,
        &[vec![any], vec![any]],
        Some(expected),
        &mut bindings,
    );

    assert_eq!(bindings.get("class:S"), Some(&caller_s));
    assert_eq!(bindings.get("class:A"), Some(&method_b));
}

#[test]
fn constructor_result_seed_leaves_star_projected_formals_open() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let owner = crate::types::type_name("sample/ParametersRequest");
    let formals = vec!["class:B".to_string(), "class:R".to_string()];
    let caller_r = Ty::ty_param("method:R", any);
    let expected = Ty::obj_args_name(owner, &[Ty::star_projection(any), caller_r]);
    let mut bindings = GSigBinds::default();

    seed_unbound_constructor_result_from_symbols(
        &crate::libraries::EmptySymbolSource,
        owner,
        &formals,
        &[vec![any], vec![any]],
        Some(expected),
        &mut bindings,
    );

    assert_eq!(bindings.get("class:B"), None);
    assert_eq!(bindings.get("class:R"), Some(&caller_r));

    let mut both_stars = GSigBinds::default();
    seed_unbound_constructor_result_from_symbols(
        &crate::libraries::EmptySymbolSource,
        owner,
        &formals,
        &[vec![any], vec![any]],
        Some(Ty::obj_args_name(
            owner,
            &[Ty::star_projection(any), Ty::star_projection(any)],
        )),
        &mut both_stars,
    );
    assert!(both_stars.is_empty());
}

#[test]
fn null_argument_materializes_the_bottom_of_a_nullable_generic_parameter() {
    let formal = Ty::ty_param("T", Ty::obj("kotlin/Any"));
    let mut bindings = GSigBinds::default();

    unify_inferred_ty(Ty::nullable(formal), Ty::Null, &mut bindings);

    assert_eq!(bindings.get("T"), Some(&Ty::Nothing));
}

#[test]
fn callable_reference_expectation_keeps_inputs_fixed_and_postpones_results() {
    let t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
    let r = Ty::ty_param("R", Ty::nullable(Ty::obj("kotlin/Any")));
    let signature = GenericSig {
        formals: vec![
            crate::types::TyParamName::new("T"),
            crate::types::TyParamName::new("R"),
        ],
        formal_bounds: vec![vec![], vec![]],
        receiver: None,
        params: vec![Ty::fun(vec![t], r)],
        ret: Ty::Unit,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let bindings = GSigBinds::from_iter([("T".into(), Ty::String), ("R".into(), Ty::String)]);

    let expected = callable_reference_expected_bindings(
        &crate::libraries::EmptySymbolSource,
        &signature,
        0,
        0,
        &bindings,
        &crate::fx_hash::HashSet::default(),
    );

    assert_eq!(expected.get("T"), Some(&Ty::String));
    assert!(!expected.contains_key("R"));

    let selected = crate::fx_hash::HashSet::from_iter([crate::types::TyParamName::new("R")]);
    let expected = callable_reference_expected_bindings(
        &crate::libraries::EmptySymbolSource,
        &signature,
        0,
        0,
        &bindings,
        &selected,
    );
    assert_eq!(expected.get("R"), Some(&Ty::String));
}

#[test]
fn callable_reference_expectation_keeps_invariant_expected_result_equalities() {
    let r = Ty::ty_param("R", Ty::nullable(Ty::obj("kotlin/Any")));
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("R")],
        formal_bounds: vec![vec![]],
        receiver: None,
        params: vec![Ty::fun(vec![], r)],
        ret: Ty::fun(vec![r], r),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let bindings = GSigBinds::from_iter([("R".into(), Ty::String)]);
    let fixed = expected_result_equality_formals(
        &crate::libraries::EmptySymbolSource,
        &signature,
        Ty::fun(vec![Ty::String], Ty::String),
        &bindings,
    );

    let expected = callable_reference_expected_bindings(
        &crate::libraries::EmptySymbolSource,
        &signature,
        0,
        0,
        &bindings,
        &fixed,
    );
    assert_eq!(expected.get("R"), Some(&Ty::String));
}

#[test]
fn a_platform_collection_result_uses_one_face_for_binding_and_constraints() {
    struct CollectionFaces {
        lower: Ty,
        upper: Ty,
    }

    impl SymbolSource for CollectionFaces {
        fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
            if lower == self.lower {
                self.upper
            } else {
                lower
            }
        }
    }

    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let key = crate::types::TyParamName::new("K");
    let value = crate::types::TyParamName::new("V");
    let signature = GenericSig {
        formals: vec![key, value],
        formal_bounds: vec![vec![], vec![]],
        receiver: None,
        params: Vec::new(),
        ret: Ty::obj_args(
            "test/ReadOnly",
            &[Ty::ty_param("K", any), Ty::ty_param("V", any)],
        ),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let concrete = Ty::obj("test/Concrete");
    let arguments = [Ty::String, Ty::out_projection(concrete)];
    let source = CollectionFaces {
        lower: Ty::obj_args("test/Mutable", &arguments),
        upper: Ty::obj_args("test/ReadOnly", &arguments),
    };
    for expected in [
        Ty::platform_nullable(source.lower),
        Ty::mutability_flexible(source.lower),
    ] {
        let bindings =
            infer_generic_return_bindings_from_symbols(&source, &signature, expected, |_, _| true)
                .expect("the read-only face constrains both result parameters");
        assert_eq!(bindings.get("K"), Some(&Ty::String));
        assert_eq!(bindings.get("V"), Some(&concrete));
        assert_eq!(
            expected_constrained_result_formals(&source, &signature, expected),
            crate::fx_hash::HashSet::from_iter([key, value]),
        );
        assert_eq!(
            unprojected_expected_result_formals(&source, &signature, expected, &bindings),
            crate::fx_hash::HashSet::from_iter([key]),
        );
    }
    assert!(infer_generic_return_bindings_from_symbols(
        &source,
        &signature,
        source.lower,
        |_, _| true
    )
    .is_none());
}

#[test]
fn nested_flexible_result_occurrence_is_an_expected_equality() {
    let any = Ty::platform_nullable(Ty::obj("kotlin/Any"));
    let variable = Ty::ty_param("T", any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![Ty::platform_nullable(variable)],
        ret: Ty::fun(Vec::new(), Ty::platform_nullable(variable)),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let expected = Ty::fun(Vec::new(), Ty::String);
    let expected_bindings = GSigBinds::from_iter([("T".into(), Ty::String)]);

    assert_eq!(
        formal_variance_in_type(&crate::libraries::EmptySymbolSource, signature.ret, "T"),
        Some(crate::types::TypeVariance::Out),
        "the flexible occurrence, not invariant variance, owns this equality"
    );
    assert_eq!(
        expected_result_equality_formals(
            &crate::libraries::EmptySymbolSource,
            &signature,
            expected,
            &expected_bindings,
        ),
        crate::fx_hash::HashSet::from_iter([crate::types::TyParamName::new("T")])
    );
}

#[test]
fn root_flexible_result_occurrence_is_not_an_expected_equality() {
    let any = Ty::platform_nullable(Ty::obj("kotlin/Any"));
    let variable = Ty::ty_param("T", any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![Ty::platform_nullable(variable)],
        ret: Ty::platform_nullable(variable),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let expected_bindings = GSigBinds::from_iter([("T".into(), Ty::String)]);
    let nullable = Ty::nullable(Ty::String);
    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, nullable, false)],
        None,
    );

    assert_eq!(inferred.bindings.get("T"), Some(&nullable));
    assert_eq!(
        inferred.nullable_flexible_roots,
        crate::fx_hash::HashSet::from_iter(["T".to_string()])
    );
    assert!(expected_result_equality_formals(
        &crate::libraries::EmptySymbolSource,
        &signature,
        Ty::String,
        &expected_bindings,
    )
    .is_empty());
}

#[test]
fn contravariant_nested_flexible_occurrence_is_not_an_expected_equality() {
    let any = Ty::platform_nullable(Ty::obj("kotlin/Any"));
    let variable = Ty::ty_param("T", any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![Ty::platform_nullable(variable)],
        ret: Ty::fun(vec![Ty::platform_nullable(variable)], Ty::String),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let expected = Ty::fun(vec![Ty::String], Ty::String);
    let expected_bindings = GSigBinds::from_iter([("T".into(), Ty::String)]);

    assert_eq!(
        formal_variance_in_type(&crate::libraries::EmptySymbolSource, signature.ret, "T"),
        Some(crate::types::TypeVariance::In)
    );
    assert!(expected_result_equality_formals(
        &crate::libraries::EmptySymbolSource,
        &signature,
        expected,
        &expected_bindings,
    )
    .is_empty());
}

#[test]
fn projected_expected_result_does_not_widen_an_argument_binding() {
    let any = Ty::obj("kotlin/Any");
    let nullable_any = Ty::nullable(any);
    let x = Ty::ty_param("X", nullable_any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("X")],
        formal_bounds: vec![vec![]],
        receiver: None,
        params: vec![Ty::obj_args("test/Box", &[x])],
        ret: Ty::obj_args("test/Box", &[x]),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let expected = Ty::obj_args("test/Box", &[Ty::out_projection(nullable_any)]);
    let expected_bindings = GSigBinds::from_iter([("X".into(), nullable_any)]);
    let mut bindings = GSigBinds::from_iter([("X".into(), any)]);

    widen_invariant_expected_bindings(
        &crate::libraries::EmptySymbolSource,
        &signature,
        0,
        &GSigBinds::default(),
        &mut bindings,
        ExpectedResult::new(&expected_bindings, expected, &Default::default()),
        |actual, bound| actual == bound || bound == nullable_any,
    );

    assert_eq!(bindings.get("X"), Some(&any));
    assert!(expected_result_equality_formals(
        &crate::libraries::EmptySymbolSource,
        &signature,
        expected,
        &expected_bindings,
    )
    .is_empty());
}

#[test]
fn whole_vararg_array_inference_descends_through_out_projection() {
    let k = Ty::ty_param("K", Ty::nullable(Ty::obj("kotlin/Any")));
    let v = Ty::ty_param("V", Ty::nullable(Ty::obj("kotlin/Any")));
    let signature = GenericSig {
        formals: vec![
            crate::types::TyParamName::new("K"),
            crate::types::TyParamName::new("V"),
        ],
        formal_bounds: vec![vec![], vec![]],
        receiver: None,
        params: vec![Ty::obj_args(
            "kotlin/Array",
            &[Ty::obj_args("kotlin/Pair", &[k, v])],
        )],
        ret: k,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let actual = Ty::obj_args(
        "kotlin/Array",
        &[Ty::out_projection(Ty::obj_args(
            "kotlin/Pair",
            &[Ty::String, Ty::Int],
        ))],
    );

    let bindings = infer_generic_call_bindings(&signature, [(0, actual, true)], Some(0));

    assert_eq!(bindings.get("K"), Some(&Ty::String));
    assert_eq!(bindings.get("V"), Some(&Ty::Int));

    let bindings = infer_generic_call_bindings_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, actual, true)],
        Some(0),
    );
    assert_eq!(bindings.get("K"), Some(&Ty::String));
    assert_eq!(bindings.get("V"), Some(&Ty::Int));
}

#[test]
fn inferred_dependency_materializes_an_otherwise_unobserved_bound_formal() {
    let any = Ty::obj("kotlin/Any");
    let e = Ty::ty_param("E", any);
    let signature = GenericSig {
        formals: vec![
            crate::types::TyParamName::new("T"),
            crate::types::TyParamName::new("E"),
        ],
        formal_bounds: vec![vec![Ty::obj_args("test/KFunction", &[e])], vec![any]],
        receiver: None,
        params: vec![Ty::obj_args("test/A", &[e])],
        ret: Ty::obj_args("kotlin/Pair", &[Ty::String, e]),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let mut bindings = GSigBinds::from_iter([("E".into(), any)]);

    complete_dependency_instantiated_bound_bindings(&signature, &mut bindings, 0);

    assert_eq!(
        bindings.get("T"),
        Some(&Ty::obj_args("test/KFunction", &[any]))
    );

    let plain = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![],
        ret: Ty::Unit,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let mut unconstrained = GSigBinds::default();
    complete_dependency_instantiated_bound_bindings(&plain, &mut unconstrained, 0);
    assert!(unconstrained.is_empty());
}

#[test]
fn captured_self_bound_keeps_denotable_caller_type_parameters() {
    let any = Ty::obj("kotlin/Any");
    let nullable_any = Ty::nullable(any);
    let data = Ty::ty_param("caller:U", any);
    let self_formal = Ty::ty_param(
        "owner:S",
        Ty::obj_args(
            "test/Entity",
            &[
                Ty::ty_param("owner:D", nullable_any),
                Ty::ty_param("owner:S", nullable_any),
            ],
        ),
    );
    let captured_self = Ty::star_projection(Ty::obj_args("test/Entity", &[data, self_formal]));
    let method = Ty::ty_param("method:T", captured_self);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("method:T")],
        formal_bounds: vec![vec![captured_self]],
        receiver: Some(Ty::obj_args("test/Entity", &[data, captured_self])),
        params: vec![nullable_any],
        ret: method,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let receiver_bindings =
        GSigBinds::from_iter([("owner:D".into(), data), ("owner:S".into(), captured_self)]);
    let mut bindings = GSigBinds::default();

    complete_return_only_captured_receiver_bindings(
        &signature,
        &receiver_bindings,
        &mut bindings,
        0,
    );

    assert_eq!(
        bindings.get("method:T"),
        Some(&Ty::obj_args(
            "test/Entity",
            &[data, Ty::star_projection(nullable_any)],
        ))
    );
}

#[test]
fn projected_expected_argument_solves_the_return_variable() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let formal = Ty::ty_param("T", any);
    let star = Ty::star_projection(any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![Vec::new()],
        receiver: None,
        params: vec![],
        ret: Ty::obj_args(
            "fixtures/Box",
            &[
                formal,
                star,
                Ty::obj_args("kotlin/collections/List", &[formal]),
            ],
        ),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let expected = Ty::obj_args(
        "fixtures/Box",
        &[
            Ty::in_projection(Ty::String),
            star,
            Ty::obj_args("kotlin/collections/List", &[Ty::String]),
        ],
    );

    assert_eq!(
        infer_generic_return_bindings(&signature, expected, |actual, bound| actual == bound)
            .as_ref()
            .and_then(|bindings| bindings.get("T"))
            .copied(),
        Some(Ty::String)
    );
}

#[test]
fn expected_result_cannot_replace_a_recursive_declared_bound() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let bound_formal = Ty::ty_param("T", any);
    let comparable = Ty::obj_args("kotlin/Comparable", &[bound_formal]);
    let formal = Ty::ty_param("T", comparable);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![comparable]],
        receiver: None,
        params: vec![],
        ret: Ty::nullable(formal),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    assert_eq!(
        infer_generic_return_bindings(
            &signature,
            Ty::nullable(Ty::obj("test/Unrelated")),
            |actual, bound| actual == bound,
        ),
        None
    );
}

#[test]
fn expected_result_can_intersect_an_independent_declared_bound() {
    let bound = Ty::obj("test/Bound");
    let formal = Ty::ty_param("T", bound);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![bound]],
        receiver: None,
        params: vec![],
        ret: Ty::nullable(formal),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let expected = Ty::nullable(Ty::obj("test/Expected"));

    assert_eq!(
        infer_generic_return_bindings(&signature, expected, |actual, bound| actual == bound),
        Some(GSigBinds::from_iter([(
            "T".into(),
            Ty::obj("test/Expected")
        )]))
    );
}

#[test]
fn flexible_member_return_seeds_the_receivers_symbolic_argument() {
    // `Shelf<X, Y>.get(A): B!` applied inside `fun <X, Y>`: the provider return is already `Y!`,
    // and `Y` is not a formal of the member. The recovery must see through the platform wrapper
    // just as it sees through `Nullable`, or `Y` stays unbound and is erased to its bound.
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let caller_value = Ty::ty_param("caller:Y", any);
    let flexible = Ty::platform_nullable(caller_value);
    let mut bindings = GSigBinds::default();

    seed_undeclared_return_bindings(flexible, flexible, &[], &mut bindings);

    assert_eq!(bindings.get("caller:Y"), Some(&caller_value));
    assert_eq!(ty_subst(flexible, &bindings), flexible);
}

fn nullable_any_bound_signature(params: Vec<Ty>, ret: Ty) -> GenericSig {
    let any = Ty::obj("kotlin/Any");
    GenericSig {
        formals: vec![crate::types::TyParamName::new("R")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params,
        ret,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    }
}

#[test]
fn nullable_any_bound_solves_to_definitely_non_null_and_substitutes_as_nullable() {
    let caller = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
    let formal = Ty::nullable(Ty::ty_param("R", Ty::obj("kotlin/Any")));
    let signature = nullable_any_bound_signature(vec![formal], formal);
    let solved = caller.contributed_through_nullable_formal();

    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, caller, false)],
        None,
    );

    assert!(matches!(solved.kind(), TyKind::DefinitelyNotNull(_)));
    assert_eq!(inferred.bindings.get("R"), Some(&solved));
    assert!(inferred.bound_violation.is_none());
    let substituted = ty_subst(signature.ret, &inferred.bindings);
    assert_eq!(substituted, Ty::nullable(caller));
    assert_eq!(
        substituted.non_null().ty_param_bound(),
        Some(Ty::nullable(Ty::obj("kotlin/Any")))
    );

    let nullable_actual = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, Ty::nullable(caller), false)],
        None,
    );
    assert_eq!(nullable_actual.bindings.get("R"), Some(&solved));
    assert!(nullable_actual.bound_violation.is_none());
    assert_eq!(
        ty_subst(signature.ret, &nullable_actual.bindings),
        Ty::nullable(caller)
    );
}

#[test]
fn nullable_formal_drops_unneeded_dnn_provenance_when_its_bound_accepts_the_caller() {
    let any = Ty::obj("kotlin/Any");
    let nullable_any = Ty::nullable(any);
    let caller = Ty::ty_param("caller:T", nullable_any);
    let formal = Ty::ty_param("callee:R", nullable_any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("callee:R")],
        formal_bounds: vec![vec![nullable_any]],
        receiver: None,
        params: vec![Ty::nullable(formal)],
        ret: formal,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, Ty::nullable(caller), false)],
        None,
    );

    assert_eq!(inferred.bindings.get("callee:R"), Some(&caller));
    assert!(inferred.bound_violation.is_none());
    assert_eq!(ty_subst(signature.ret, &inferred.bindings), caller);
}

#[test]
fn nullable_and_exact_dnn_paths_merge_without_losing_the_caller_bound() {
    let caller = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
    let formal = Ty::ty_param("R", Ty::obj("kotlin/Any"));
    let nullable_formal = Ty::nullable(formal);
    let signature = nullable_any_bound_signature(vec![nullable_formal, formal], nullable_formal);
    let compact = caller.definitely_non_null();
    let provenance = caller.contributed_through_nullable_formal();

    assert_ne!(provenance, compact);
    assert!(matches!(provenance.kind(), TyKind::DefinitelyNotNull(_)));
    let flexible_collection = Ty::mutability_flexible(Ty::obj_args(
        "kotlin/collections/MutableMap",
        &[Ty::String, Ty::String],
    ));
    for (left, right, expected) in [
        (provenance, compact, provenance),
        (compact, provenance, provenance),
        (
            flexible_collection,
            flexible_collection,
            flexible_collection,
        ),
    ] {
        assert_eq!(
            merge_inferred_ty_from_symbols(Some(&crate::libraries::EmptySymbolSource), left, right),
            expected,
            "the semantic join must retain type qualifiers for {left:?} and {right:?}"
        );
    }
    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, caller, false), (1, compact, false)],
        None,
    );

    assert_eq!(inferred.bindings.get("R"), Some(&provenance));
    assert!(inferred.bound_violation.is_none());
    assert_eq!(
        ty_subst(signature.ret, &inferred.bindings),
        Ty::nullable(caller)
    );
}

#[test]
fn non_null_any_bound_keeps_its_recorded_bound_through_nullable_substitution() {
    let any = Ty::obj("kotlin/Any");
    let caller = Ty::ty_param("T", any);
    let formal = Ty::nullable(Ty::ty_param("R", any));
    let signature = nullable_any_bound_signature(vec![formal], formal);

    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, caller, false)],
        None,
    );

    assert_eq!(caller.contributed_through_nullable_formal(), caller);
    assert_eq!(inferred.bindings.get("R"), Some(&caller));
    assert!(inferred.bound_violation.is_none());
    let substituted = ty_subst(signature.ret, &inferred.bindings);
    assert_eq!(substituted, Ty::nullable(caller));
    assert_eq!(substituted.non_null().ty_param_bound(), Some(any));
}

#[test]
fn mixed_nullable_and_bare_any_bound_keeps_the_bound_violation() {
    let caller = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
    let bare = Ty::ty_param("R", Ty::obj("kotlin/Any"));
    let nullable = Ty::nullable(bare);
    let signature = nullable_any_bound_signature(vec![bare, nullable], nullable);

    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, caller, false), (1, caller, false)],
        None,
    );

    assert_eq!(
        inferred.bound_violation,
        Some(GenericBoundViolation {
            argument: 0,
            expected: Ty::obj("kotlin/Any"),
            actual: caller,
            formal: 0,
            uninferred: false,
        })
    );
}

#[test]
fn nullable_input_fixes_a_root_flexible_variable_before_expected_result_inference() {
    let any = Ty::platform_nullable(Ty::obj("kotlin/Any"));
    let variable = Ty::ty_param("T", any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![Ty::platform_nullable(variable)],
        ret: Ty::platform_nullable(Ty::obj_args("kotlin/collections/MutableList", &[variable])),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let actual = Ty::nullable(Ty::String);

    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, actual, false)],
        None,
    );

    assert_eq!(inferred.bindings.get("T"), Some(&actual));
    assert_eq!(inferred.nullable_flexible_roots.len(), 1);
    assert!(inferred.nullable_flexible_roots.contains("T"));
}

#[test]
fn a_null_literal_does_not_freeze_a_root_flexible_variable() {
    let any = Ty::platform_nullable(Ty::obj("kotlin/Any"));
    let variable = Ty::ty_param("T", any);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![Ty::platform_nullable(variable)],
        ret: Ty::platform_nullable(Ty::obj_args("kotlin/collections/MutableList", &[variable])),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [(0, Ty::Null, false)],
        None,
    );

    assert_eq!(inferred.bindings.get("T"), Some(&Ty::nullable(Ty::Nothing)));
    assert!(inferred.nullable_flexible_roots.is_empty());
}

#[test]
fn a_structural_argument_owns_the_binding_before_a_nullable_flexible_slot() {
    let any = Ty::platform_nullable(Ty::obj("kotlin/Any"));
    let variable = Ty::ty_param("T", any);
    let slot = |argument| Ty::obj_args("sample/Slot", &[argument]);
    let signature = GenericSig {
        formals: vec![crate::types::TyParamName::new("T")],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![slot(variable), Ty::platform_nullable(variable)],
        ret: Ty::Unit,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [
            (0, slot(Ty::Boolean), false),
            (1, Ty::nullable(Ty::Nothing), false),
        ],
        None,
    );

    assert_eq!(inferred.bindings.get("T"), Some(&Ty::Boolean));
    assert!(inferred.nullable_flexible_roots.is_empty());
}

/// `fun <R, T : R> Result<T>.getOrDefault(defaultValue: R): R` on a receiver whose argument is the
/// callee's own `R` (the open result of an uninferred `runCatching { unresolved }`): `T`'s lower
/// input `R` propagates through the declaration bound `T : R` as `R <: R`, which records nothing.
/// Propagation reaches its fixed point instead of counting that dropped input as progress forever.
#[test]
fn a_bound_propagation_that_records_nothing_reaches_its_fixed_point() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let r = Ty::ty_param("R", any);
    let t = Ty::ty_param("T", r);
    let signature = GenericSig {
        formals: vec![
            crate::types::TyParamName::new("R"),
            crate::types::TyParamName::new("T"),
        ],
        formal_bounds: vec![vec![], vec![r]],
        receiver: Some(Ty::obj_args("kotlin/Result", &[t])),
        params: vec![r],
        ret: r,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let constrained = infer_generic_call_constraints_with_receiver_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        Some(Ty::obj_args("kotlin/Result", &[r])),
        [(0, Ty::Int, false)],
        None,
    );

    assert_eq!(constrained.bindings.get("R"), Some(&Ty::Int));
}

#[test]
fn a_definitely_non_null_argument_joins_its_own_parameter_to_that_parameter() {
    // `class Op<T, S : T>(a: Inv<T>, b: Inv<S>, c: Inv<T & Any>)` called as `Op(t, s, tAny)` with
    // a caller's `T`, `S : T` and `T & Any`: the formal `T` joins `T` and `T & Any` to `T`, so the
    // caller's `S` still fits `S : T`.
    let nullable_any = Ty::nullable(Ty::obj("kotlin/Any"));
    let caller_t = Ty::ty_param("caller:T", nullable_any);
    let caller_s = Ty::ty_param("caller:S", caller_t);
    let formal_t = Ty::ty_param("T", nullable_any);
    let formal_s = Ty::ty_param("S", formal_t);
    let inv = |argument: Ty| Ty::obj_args("Inv", &[argument]);
    let signature = GenericSig {
        formals: vec!["T".into(), "S".into()],
        formal_bounds: vec![vec![nullable_any], vec![formal_t]],
        receiver: None,
        params: vec![
            inv(formal_t),
            inv(formal_s),
            inv(formal_t.definitely_non_null()),
        ],
        ret: inv(formal_s),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let inferred = infer_generic_call_constraints_from_symbols(
        &crate::libraries::EmptySymbolSource,
        &signature,
        [
            (0, inv(caller_t), false),
            (1, inv(caller_s), false),
            (2, inv(caller_t.definitely_non_null()), false),
        ],
        None,
    );

    assert_eq!(inferred.bindings.get("T"), Some(&caller_t));
    assert_eq!(inferred.bindings.get("S"), Some(&caller_s));
    assert!(inferred.bound_violations.is_empty());
}

/// `class Nest<T> : Link<Nest<List<T>>>`: every application reaches `Link` one level deeper.
struct ExpandingNest;

impl crate::symbol_source::SymbolSource for ExpandingNest {
    fn symbols(
        &self,
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
        let identity = namespace.existing_classifier(name);
        let classifier = identity
            .filter(|identity| identity.matches("test/Nest"))
            .map(|_| {
                let any = Ty::nullable(Ty::obj("kotlin/Any"));
                let mut classifier = crate::libraries::LibraryType::declaration_header();
                classifier.type_parameters =
                    crate::types::TypeParameters::invariant(vec!["T".to_string()], vec![vec![any]]);
                classifier.own_type_parameter_count = 1;
                let deeper = Ty::obj_args("kotlin/collections/List", &[Ty::ty_param("T", any)]);
                classifier.supertype_templates = vec![Ty::obj_args(
                    "test/Link",
                    &[Ty::obj_args("test/Nest", &[deeper])],
                )];
                std::sync::Arc::new(classifier)
            });
        std::sync::Arc::new(crate::libraries::ResolvedSymbols {
            classifier_name: classifier.as_ref().and(identity),
            classifier,
            ..crate::libraries::ResolvedSymbols::default()
        })
    }
}

#[test]
fn mutually_recursive_classifier_bounds_stop_at_the_incorporation_depth() {
    // `fun <A : Link<B>, B : Link<A>> f(a: A)` called as `f(Nest<String>())`.
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let a = Ty::ty_param("callee:A", any);
    let b = Ty::ty_param("callee:B", any);
    let a_bound = Ty::obj_args("test/Link", &[b]);
    let b_bound = Ty::obj_args("test/Link", &[a]);
    let signature = GenericSig {
        formals: vec!["callee:A".into(), "callee:B".into()],
        formal_bounds: vec![vec![a_bound], vec![b_bound]],
        receiver: None,
        params: vec![Ty::ty_param("callee:A", a_bound)],
        ret: Ty::Unit,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let actual = Ty::obj_args("test/Nest", &[Ty::String]);
    let inferred = infer_generic_call_constraints_from_symbols(
        &ExpandingNest,
        &signature,
        [(0, actual, false)],
        None,
    );
    let list = |element| Ty::obj_args("kotlin/collections/List", &[element]);
    assert_eq!(inferred.lower_inputs.get("callee:A"), Some(&vec![actual]));
    assert_eq!(
        inferred.lower_inputs.get("callee:B"),
        Some(&vec![Ty::obj_args("test/Nest", &[list(Ty::String)])])
    );
}

#[test]
fn return_inference_binds_caller_same_name_type_parameter_through_shared_path() {
    let any = Ty::obj("kotlin/Any");
    let any_nullable = Ty::nullable(any);
    let callee_t = Ty::ty_param("T", any);
    let source = crate::libraries::EmptySymbolSource;

    let direct_sig = GenericSig {
        formals: vec!["T".into()],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: Vec::new(),
        ret: callee_t,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let caller_nonnull_t = Ty::ty_param("T", any);
    let direct = infer_generic_return_bindings_from_symbols(
        &source,
        &direct_sig,
        caller_nonnull_t,
        |actual, bound| crate::symbol_resolver::resolution_subtype(&source, actual, bound),
    );
    assert_eq!(
        direct.and_then(|binds| binds.get("T").copied()),
        Some(caller_nonnull_t),
    );

    let caller_nullable_t = Ty::ty_param("T", any_nullable);
    let dnn = caller_nullable_t.contributed_through_nullable_formal();
    let from_dnn =
        infer_generic_return_bindings_from_symbols(&source, &direct_sig, dnn, |actual, bound| {
            crate::symbol_resolver::resolution_subtype(&source, actual, bound)
        });
    assert_eq!(
        from_dnn.and_then(|binds| binds.get("T").copied()),
        Some(dnn)
    );

    let bound_mismatch_sig = GenericSig {
        formals: vec!["T".into()],
        formal_bounds: vec![vec![Ty::obj_args("kotlin/Comparable", &[callee_t])]],
        receiver: None,
        params: Vec::new(),
        ret: callee_t,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let rejected_nullable = infer_generic_return_bindings_from_symbols(
        &source,
        &bound_mismatch_sig,
        caller_nullable_t,
        |actual, bound| crate::symbol_resolver::resolution_subtype(&source, actual, bound),
    );
    assert_eq!(rejected_nullable, None);

    let open_var = Ty::type_variable("T".into(), any);
    let skipped_open_var = infer_generic_return_bindings_from_symbols(
        &source,
        &direct_sig,
        open_var,
        |actual, bound| crate::symbol_resolver::resolution_subtype(&source, actual, bound),
    );
    assert_eq!(skipped_open_var, None);

    let nullable_ret_sig = GenericSig {
        formals: vec!["T".into()],
        formal_bounds: vec![vec![any_nullable]],
        receiver: None,
        params: Vec::new(),
        ret: Ty::nullable(Ty::ty_param("T", any_nullable)),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let nullable_preserved = infer_generic_return_bindings_from_symbols(
        &source,
        &nullable_ret_sig,
        Ty::nullable(caller_nullable_t),
        |actual, bound| crate::symbol_resolver::resolution_subtype(&source, actual, bound),
    );
    assert_eq!(
        nullable_preserved.and_then(|binds| binds.get("T").copied()),
        Some(caller_nullable_t.contributed_through_nullable_formal()),
    );

    let boxed_sig = GenericSig {
        formals: vec!["T".into()],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: Vec::new(),
        ret: Ty::obj_args("demo/Box", &[callee_t]),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let boxed = infer_generic_return_bindings_from_symbols(
        &source,
        &boxed_sig,
        Ty::obj_args("demo/Box", &[caller_nonnull_t]),
        |actual, bound| crate::symbol_resolver::resolution_subtype(&source, actual, bound),
    );
    assert_eq!(
        boxed.and_then(|binds| binds.get("T").copied()),
        Some(caller_nonnull_t),
    );
}

#[test]
fn return_inference_keeps_same_name_type_param_when_returned_by_lambda_parameter() {
    let any = Ty::obj("kotlin/Any");
    let callee_t = Ty::ty_param("T", any);
    let caller_t = Ty::ty_param("T", any);
    let source = crate::libraries::EmptySymbolSource;

    let sig = GenericSig {
        formals: vec!["T".into()],
        formal_bounds: vec![vec![any]],
        receiver: None,
        params: vec![Ty::fun(Vec::new(), callee_t)],
        ret: Ty::obj_args("demo/Box", &[callee_t]),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let retained = infer_generic_return_bindings_from_symbols(
        &source,
        &sig,
        Ty::obj_args("demo/Box", &[caller_t]),
        |actual, bound| crate::symbol_resolver::resolution_subtype(&source, actual, bound),
    );
    assert_eq!(
        retained.and_then(|binds| binds.get("T").copied()),
        Some(caller_t),
    );

    let star_projected = infer_generic_return_bindings_from_symbols(
        &source,
        &sig,
        Ty::obj_args("demo/Box", &[Ty::star_projection(any)]),
        |actual, bound| crate::symbol_resolver::resolution_subtype(&source, actual, bound),
    );
    assert_eq!(star_projected, None);
}

#[test]
fn inferred_empty_intersections_recognizes_pre_met_contravariant_intersection() {
    struct FinalAndInterface;

    impl SymbolSource for FinalAndInterface {
        fn symbols(
            &self,
            namespace: crate::symbol_source::SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
            let identity = namespace.existing_classifier(name);
            let classifier = identity.and_then(|id| {
                if id.matches("test/Final") || id.matches("test/Other") {
                    Some(std::sync::Arc::new(
                        crate::libraries::LibraryType::declaration_header(),
                    ))
                } else if id.matches("test/Iface") {
                    let mut iface = crate::libraries::LibraryType::declaration_header();
                    iface.kind = crate::libraries::TypeKind::Interface;
                    Some(std::sync::Arc::new(iface))
                } else {
                    None
                }
            });
            std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                classifier_name: classifier.as_ref().and(identity),
                classifier,
                ..crate::libraries::ResolvedSymbols::default()
            })
        }
    }

    let s = crate::types::TyParamName::new("S");
    let final_ty = Ty::obj("test/Final");
    let iface_ty = Ty::obj("test/Iface");
    let other_ty = Ty::obj("test/Other");
    let signature = GenericSig {
        formals: vec![s],
        formal_bounds: vec![vec![iface_ty]],
        receiver: None,
        params: Vec::new(),
        ret: Ty::Unit,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let denotable_uppers = vec![("S".to_string(), final_ty)];

    let mut pre_met = GSigBinds::default();
    pre_met.insert(s, Ty::intersection(&[final_ty, iface_ty]));
    let reported = inferred_empty_intersections(
        &FinalAndInterface,
        &signature,
        &pre_met,
        &denotable_uppers,
        &[],
        false,
    );
    assert_eq!(reported.len(), 1);
    assert_eq!(reported[0].formal, s);
    assert!(matches!(
        reported[0].kind,
        EmptyIntersectionKind::FinalClassAndInterface
    ));
    assert_eq!(
        reported[0].solution,
        Ty::intersection(&[iface_ty, final_ty])
    );
    assert_eq!(reported[0].display_bounds, vec![iface_ty, final_ty]);
    assert!(!reported[0].nullable);

    // When `S`'s bound depends on `T` (`<T, S : T?>`), the receiver's upper bound precedes the
    // substituted bound and nullable bounds retain `?` on both display parts.
    let t = crate::types::TyParamName::new("T");
    let dependent_sig = GenericSig {
        formals: vec![t, s],
        formal_bounds: vec![
            vec![],
            vec![Ty::nullable(Ty::ty_param(
                "T",
                Ty::nullable(Ty::obj("kotlin/Any")),
            ))],
        ],
        receiver: None,
        params: Vec::new(),
        ret: Ty::Unit,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    let final_nullable = Ty::nullable(final_ty);
    let iface_nullable = Ty::nullable(iface_ty);
    let mut dependent_binds = GSigBinds::default();
    dependent_binds.insert(t, iface_ty);
    dependent_binds.insert(s, Ty::intersection(&[final_nullable, iface_nullable]));
    let dependent_reported = inferred_empty_intersections(
        &FinalAndInterface,
        &dependent_sig,
        &dependent_binds,
        &[("S".to_string(), final_nullable)],
        &[],
        false,
    );
    assert_eq!(dependent_reported.len(), 1);
    assert_eq!(
        dependent_reported[0].display_bounds,
        vec![final_nullable, iface_nullable]
    );
    assert_eq!(dependent_reported[0].incompatible, [final_ty, iface_ty]);
    assert!(dependent_reported[0].nullable);

    let mut nothing_override = GSigBinds::default();
    nothing_override.insert(s, Ty::Nothing);
    assert!(inferred_empty_intersections(
        &FinalAndInterface,
        &signature,
        &nothing_override,
        &denotable_uppers,
        &[],
        false,
    )
    .is_empty());

    let mut concrete_lower = GSigBinds::default();
    concrete_lower.insert(s, other_ty);
    assert!(inferred_empty_intersections(
        &FinalAndInterface,
        &signature,
        &concrete_lower,
        &denotable_uppers,
        &[],
        false,
    )
    .is_empty());
}
