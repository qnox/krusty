use super::*;

struct EmptySource;
impl crate::symbol_source::SymbolSource for EmptySource {}

#[test]
fn captured_formals_do_not_make_a_fixed_constructor_generic() {
    let owner = type_name("test/Outer$Inner");
    let mut declaration = crate::libraries::LibraryType::declaration_header();
    declaration.is_kotlin = true;
    declaration.is_nested = true;
    declaration.outer_instance = Some(type_name("test/Outer"));
    for own_type_parameter_count in [0, 1] {
        let formals = if own_type_parameter_count == 0 {
            vec!["T".to_string()]
        } else {
            vec!["U".to_string(), "T".to_string()]
        };
        declaration.type_parameters = crate::types::TypeParameters::new(
            formals.clone(),
            vec![vec![Ty::obj("kotlin/Any")]; formals.len()],
            vec![crate::types::TypeVariance::Invariant; formals.len()],
        );
        declaration.own_type_parameter_count = own_type_parameter_count;
        let candidate = CtorDelegationCandidate {
            visible: true,
            target: ResolvedCtorDelegationTarget::Super {
                owner,
                params: vec![Ty::Int],
                declaration_params: vec![Ty::Int],
                implicit_outer: Some(type_name("test/Outer")),
                stable_declaration: None,
                external_identity: None,
            },
            context_count: 0,
            param_names: vec!["value".to_string()],
            defaults: vec![false],
            vararg: None,
            supports_default_abi: false,
            low_priority: false,
            parameter_constraints: vec![ConstructorParameterConstraint::Concrete],
            implicit_integer_coercion: vec![false],
            lambda_receivers: vec![false],
        };
        let mismatch = constructor_arguments::ConstructorArgumentMismatch {
            source_argument: 0,
            expected: Ty::Int,
            actual: Ty::obj("kotlin/String"),
        };
        let mut rejection = ConstructorCandidateRejection::new(0);
        rejection.first = Some(mismatch);
        rejection.mapped_mismatches = vec![mismatch];
        rejection.argument_slots = vec![0];
        rejection.declared_arguments = vec![Ty::Int];
        let group = RejectedProviderConstructors::new(
            owner,
            &declaration,
            vec![candidate],
            vec![rejection],
        );
        let mut contenders = group
            .type_mismatches()
            .map(|(_, rejection)| {
                (
                    "constructor",
                    rejection.declared_arguments.clone(),
                    group.generic(),
                )
            })
            .collect::<Vec<_>>();
        contenders.push(("invoke", vec![Ty::Int], false));
        crate::symbol_resolver::retain_most_specific_declarations(
            &EmptySource,
            None,
            &mut contenders,
            |(_, shape, generic)| (None, shape, *generic, None),
        );
        let expected = if own_type_parameter_count == 0 {
            vec![
                ("constructor", vec![Ty::Int], false),
                ("invoke", vec![Ty::Int], false),
            ]
        } else {
            vec![("invoke", vec![Ty::Int], false)]
        };
        assert_eq!(contenders, expected);
    }
}

#[test]
fn producer_result_incorporates_only_non_contravariant_nested_formal_bounds() {
    let list_owner = type_name("kotlin/collections/List");
    let inv_owner = type_name("test/Inv");
    let out_owner = type_name("test/Out");
    let item = Ty::obj("test/Item");
    let number = Ty::obj("kotlin/Number");
    let comparable = type_name("kotlin/Comparable");
    let any_nullable = Ty::nullable(Ty::obj("kotlin/Any"));

    let nested_formal = crate::types::TyParamName::new("E");
    let nested_param = Ty::from(TyKind::TyParam(nested_formal, any_nullable));
    let list_nested = Ty::obj_args_name(list_owner, &[nested_param]);
    let inv_nested = Ty::obj_args_name(inv_owner, &[nested_param]);
    let out_nested = Ty::obj_args_name(out_owner, &[nested_param]);
    let inv_of_out_nested = Ty::obj_args_name(inv_owner, &[out_nested]);

    let nested = |ret: Ty| crate::libraries::GenericSig {
        formals: vec![nested_formal],
        formal_bounds: vec![vec![]],
        receiver: None,
        params: vec![],
        ret,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };

    let outer_formal = crate::types::TyParamName::new("T");
    let outer_formals = [outer_formal];
    let t_item = Ty::from(TyKind::TyParam(outer_formal, item));
    let t_number = Ty::from(TyKind::TyParam(outer_formal, number));

    // List<T : Item> -> true
    let list_sig = nested(list_nested);
    let list_t_item = Ty::obj_args_name(list_owner, &[t_item]);
    assert!(Checker::producer_result_incorporates_formal_bound(
        &list_sig,
        list_sig.ret,
        list_t_item,
        outer_formal,
        &outer_formals,
    ));

    // List<out T : Item> -> true
    let list_out_t_item = Ty::obj_args_name(list_owner, &[Ty::out_projection(t_item)]);
    assert!(Checker::producer_result_incorporates_formal_bound(
        &list_sig,
        list_sig.ret,
        list_out_t_item,
        outer_formal,
        &outer_formals,
    ));

    // Inv<in T : Item> -> false
    let inv_sig = nested(inv_nested);
    let inv_in_t_item = Ty::obj_args_name(inv_owner, &[Ty::in_projection(t_item)]);
    assert!(!Checker::producer_result_incorporates_formal_bound(
        &inv_sig,
        inv_sig.ret,
        inv_in_t_item,
        outer_formal,
        &outer_formals,
    ));

    // Rec<T : Comparable<T>> -> false
    let recursive_bound = Ty::obj_args_name(
        comparable,
        &[Ty::from(TyKind::TyParam(outer_formal, any_nullable))],
    );
    let t_rec = Ty::from(TyKind::TyParam(outer_formal, recursive_bound));
    let list_t_rec = Ty::obj_args_name(list_owner, &[t_rec]);
    assert!(!Checker::producer_result_incorporates_formal_bound(
        &list_sig,
        list_sig.ret,
        list_t_rec,
        outer_formal,
        &outer_formals,
    ));

    // Inv<Out<U : I>> vs Inv<T> -> false
    let nested_out_sig = nested(inv_of_out_nested);
    let inv_t_item = Ty::obj_args_name(inv_owner, &[t_item]);
    assert!(!Checker::producer_result_incorporates_formal_bound(
        &nested_out_sig,
        nested_out_sig.ret,
        inv_t_item,
        outer_formal,
        &outer_formals,
    ));

    // P<T : Number> vs bare R (both directions and bare vs bare) -> false
    let bare_sig = nested(nested_param);
    let p_t_number = Ty::obj_args_name(inv_owner, &[t_number]);
    assert!(!Checker::producer_result_incorporates_formal_bound(
        &bare_sig,
        bare_sig.ret,
        p_t_number,
        outer_formal,
        &outer_formals,
    ));
    assert!(!Checker::producer_result_incorporates_formal_bound(
        &bare_sig,
        bare_sig.ret,
        t_number,
        outer_formal,
        &outer_formals,
    ));
    assert!(!Checker::producer_result_incorporates_formal_bound(
        &inv_sig,
        inv_sig.ret,
        t_number,
        outer_formal,
        &outer_formals,
    ));
}
