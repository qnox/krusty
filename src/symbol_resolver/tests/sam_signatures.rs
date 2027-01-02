use super::*;

fn sam_classifier(
    formals: &[&str],
    supertypes: Vec<Ty>,
    members: Vec<LibraryMember>,
) -> LibraryType {
    let mut classifier = fake_library_type(Vec::new(), Vec::new());
    classifier.kind = TypeKind::Interface;
    classifier.sam_eligible = true;
    classifier.type_parameters = crate::types::TypeParameters::invariant(
        formals.iter().map(|formal| (*formal).to_string()).collect(),
        vec![Vec::new(); formals.len()],
    );
    classifier.own_type_parameter_count = formals.len();
    classifier.supertypes = supertypes
        .iter()
        .filter_map(|supertype| supertype.obj_internal())
        .collect::<Vec<_>>()
        .into();
    classifier.supertype_templates = supertypes;
    classifier.members = members;
    classifier
}

fn abstract_generic_member(name: &str, params: Vec<Ty>, ret: Ty) -> LibraryMember {
    let mut member = LibraryMember::new(name.to_string(), params.clone(), ret, String::new());
    member.generic_sig = Some(GenericSig {
        formals: Vec::new(),
        formal_bounds: Vec::new(),
        receiver: None,
        params,
        ret,
        return_policy: Default::default(),
    });
    member.set_is_abstract(true);
    member
}

#[test]
fn sam_signature_uses_the_applied_inherited_declaration() {
    let bound = Ty::nullable(Ty::obj("kotlin/Any"));
    let input = Ty::ty_param("I", bound);
    let output = Ty::ty_param("O", bound);
    let parameter = Ty::ty_param("T", bound);
    let base = sam_classifier(
        &["I", "O"],
        Vec::new(),
        vec![abstract_generic_member("apply", vec![input], output)],
    );
    let operation = sam_classifier(
        &["T"],
        vec![Ty::obj_args("test/Base", &[parameter, parameter])],
        Vec::new(),
    );
    let source = SamHierarchySource {
        classifiers: [
            (
                crate::types::type_name("test/Base"),
                std::sync::Arc::new(base),
            ),
            (
                crate::types::type_name("test/Operation"),
                std::sync::Arc::new(operation),
            ),
        ]
        .into_iter()
        .collect(),
    };

    let signature = semantic_sam_signature(&source, Ty::obj_args("test/Operation", &[Ty::String]))
        .expect("the inherited abstract declaration is the SAM");
    assert_eq!(
        signature.internal,
        crate::types::type_name("test/Operation")
    );
    assert_eq!(signature.method, "apply");
    assert_eq!(signature.params, [Ty::String]);
    assert_eq!(signature.ret, Ty::String);
}

#[test]
fn sam_signature_rejects_two_distinct_abstract_declarations() {
    let left = sam_classifier(
        &[],
        Vec::new(),
        vec![abstract_generic_member("left", Vec::new(), Ty::Unit)],
    );
    let right = sam_classifier(
        &[],
        Vec::new(),
        vec![abstract_generic_member("right", Vec::new(), Ty::Unit)],
    );
    let both = sam_classifier(
        &[],
        vec![Ty::obj("test/Left"), Ty::obj("test/Right")],
        Vec::new(),
    );
    let source = SamHierarchySource {
        classifiers: [
            (
                crate::types::type_name("test/Left"),
                std::sync::Arc::new(left),
            ),
            (
                crate::types::type_name("test/Right"),
                std::sync::Arc::new(right),
            ),
            (
                crate::types::type_name("test/Both"),
                std::sync::Arc::new(both),
            ),
        ]
        .into_iter()
        .collect(),
    };

    assert!(semantic_sam_signature(&source, Ty::obj("test/Both")).is_none());
}

#[test]
fn sam_signature_merges_platform_flexible_override_slot() {
    let kotlin = sam_classifier(
        &[],
        Vec::new(),
        vec![abstract_generic_member("get", vec![Ty::Int], Ty::Int)],
    );
    let mut java = sam_classifier(
        &[],
        Vec::new(),
        vec![abstract_generic_member(
            "get",
            vec![Ty::platform_nullable(Ty::Int)],
            Ty::platform_nullable(Ty::Int),
        )],
    );
    java.is_kotlin = false;
    let mixed = sam_classifier(
        &[],
        vec![Ty::obj("test/KotlinGet"), Ty::obj("test/JavaGet")],
        vec![abstract_generic_member("get", vec![Ty::Int], Ty::Int)],
    );
    let source = SamHierarchySource {
        classifiers: [
            (
                crate::types::type_name("test/KotlinGet"),
                std::sync::Arc::new(kotlin),
            ),
            (
                crate::types::type_name("test/JavaGet"),
                std::sync::Arc::new(java),
            ),
            (
                crate::types::type_name("test/MixedGet"),
                std::sync::Arc::new(mixed),
            ),
        ]
        .into_iter()
        .collect(),
    };

    let signature = semantic_sam_signature(&source, Ty::obj("test/MixedGet"))
        .expect("the direct Kotlin override occupies the inherited platform method slot");
    assert_eq!(signature.method, "get");
    assert_eq!(signature.params, [Ty::Int]);
    assert_eq!(signature.ret, Ty::Int);
}

#[test]
fn sam_signature_keeps_an_explicit_abstract_object_method() {
    let some_fun = sam_classifier(
        &[],
        Vec::new(),
        vec![abstract_generic_member("toString", Vec::new(), Ty::String)],
    );
    let source = SamHierarchySource {
        classifiers: [(
            crate::types::type_name("test/SomeFun"),
            std::sync::Arc::new(some_fun),
        )]
        .into_iter()
        .collect(),
    };

    let signature = semantic_sam_signature(&source, Ty::obj("test/SomeFun"))
        .expect("the directly redeclared abstract method is the SAM");
    assert_eq!(signature.method, "toString");
    assert!(signature.params.is_empty());
    assert_eq!(signature.ret, Ty::String);
}

#[test]
fn java_sam_ignores_an_explicit_abstract_object_method() {
    let mut comparator = sam_classifier(
        &["T"],
        Vec::new(),
        vec![
            abstract_generic_member("equals", vec![Ty::obj("java/lang/Object")], Ty::Boolean),
            abstract_generic_member(
                "compare",
                vec![
                    Ty::ty_param("T", Ty::obj("kotlin/Any")),
                    Ty::ty_param("T", Ty::obj("kotlin/Any")),
                ],
                Ty::Int,
            ),
        ],
    );
    comparator.is_kotlin = false;
    let source = SamHierarchySource {
        classifiers: [(
            crate::types::type_name("test/Comparator"),
            std::sync::Arc::new(comparator),
        )]
        .into_iter()
        .collect(),
    };

    let signature = semantic_sam_signature(&source, Ty::obj_args("test/Comparator", &[Ty::String]))
        .expect("Object-shaped Java declarations do not count against SAM eligibility");
    assert_eq!(signature.method, "compare");
    assert_eq!(signature.params, [Ty::String, Ty::String]);
    assert_eq!(signature.ret, Ty::Int);
}

#[test]
fn generic_constraint_collection_projects_callable_references_through_sam() {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let input = Ty::ty_param("I", any);
    let output = Ty::ty_param("O", any);
    let function = sam_classifier(
        &["I", "O"],
        Vec::new(),
        vec![abstract_generic_member("apply", vec![input], output)],
    );
    let source = SamHierarchySource {
        classifiers: [(
            crate::types::type_name("test/Function"),
            std::sync::Arc::new(function),
        )]
        .into_iter()
        .collect(),
    };
    let t = Ty::ty_param("T", any);
    let u = Ty::ty_param("U", any);
    let signature = GenericSig {
        formals: vec![
            crate::types::TyParamName::new("T"),
            crate::types::TyParamName::new("U"),
        ],
        formal_bounds: vec![vec![any], vec![any]],
        receiver: None,
        params: vec![Ty::obj_args(
            "test/Function",
            &[Ty::in_projection(t), Ty::out_projection(u)],
        )],
        ret: Ty::obj_args("test/Result", &[t]),
        return_policy: GenericReturnPolicy::Exact,
    };
    let actual = Ty::fun(vec![Ty::String], Ty::Boolean);

    let constrained = infer_generic_call_constraints_from_symbols(
        &source,
        &signature,
        [(0, actual, false)],
        None,
    );
    let mut complete = constrained.bindings.clone();
    complete.extend(constrained.tightest_upper_bindings(&source));
    assert_eq!(complete.get("T"), Some(&Ty::String));
    assert_eq!(complete.get("U"), Some(&Ty::Boolean));

    let bindings =
        infer_generic_call_bindings_from_symbols(&source, &signature, [(0, actual, false)], None);
    assert_eq!(bindings.get("T"), Some(&Ty::String));
    assert_eq!(bindings.get("U"), Some(&Ty::Boolean));
}

#[test]
fn sam_dispatch_keeps_both_diamond_declarations_and_their_declared_frames() {
    let left_t = Ty::ty_param("LeftT", Ty::nullable(Ty::obj("kotlin/Any")));
    let right_t = Ty::ty_param("RightT", Ty::nullable(Ty::obj("kotlin/Any")));
    let mut left = abstract_generic_member("apply", vec![left_t], left_t);
    left.external_identity = Some(crate::fir::ExternalCallableId::from_raw(31));
    let mut right = abstract_generic_member("apply", vec![right_t], right_t);
    right.external_identity = Some(crate::fir::ExternalCallableId::from_raw(47));
    let source = SamHierarchySource {
        classifiers: [
            (
                crate::types::type_name("test/Left"),
                std::sync::Arc::new(sam_classifier(&["LeftT"], vec![], vec![left])),
            ),
            (
                crate::types::type_name("test/Right"),
                std::sync::Arc::new(sam_classifier(&["RightT"], vec![], vec![right])),
            ),
            (
                crate::types::type_name("test/Diamond"),
                std::sync::Arc::new(sam_classifier(
                    &[],
                    vec![
                        Ty::obj_args("test/Left", &[Ty::Int]),
                        Ty::obj_args("test/Right", &[Ty::Int]),
                    ],
                    vec![],
                )),
            ),
        ]
        .into_iter()
        .collect(),
    };
    let signature = semantic_sam_signature(&source, Ty::obj("test/Diamond")).unwrap();
    assert_eq!(signature.params, vec![Ty::Int]);
    assert_eq!(signature.ret, Ty::Int);
    assert_eq!(
        signature.dispatch_methods,
        vec![
            SamMethodFrame {
                declaration: Some(SamMethodDeclaration::External(
                    crate::fir::ExternalCallableId::from_raw(31)
                )),
                parameters: vec![left_t],
                result: left_t,
                answers_function_invoke: false,
            },
            SamMethodFrame {
                declaration: Some(SamMethodDeclaration::External(
                    crate::fir::ExternalCallableId::from_raw(47)
                )),
                parameters: vec![right_t],
                result: right_t,
                answers_function_invoke: false,
            },
        ]
    );
    assert!(signature.default_methods.is_empty());
}

#[test]
fn sam_default_is_the_declaration_no_other_inherited_one_overrides() {
    // `fun interface Child : Base, Refined`, where `Refined : Base` overrides `Base.note()`: both
    // supertypes are direct, so both declarations sit at the same hierarchy depth, and Kotlin's
    // rule is that `Refined.note()` overrides `Base.note()`, not that the shallower one wins.
    let mut base_note = LibraryMember::new("note".into(), vec![], Ty::String, String::new());
    base_note.external_identity = Some(crate::fir::ExternalCallableId::from_raw(21));
    let mut refined_note = LibraryMember::new("note".into(), vec![], Ty::String, String::new());
    refined_note.external_identity = Some(crate::fir::ExternalCallableId::from_raw(22));
    let mut apply = abstract_generic_member("apply", vec![Ty::Int], Ty::Int);
    apply.external_identity = Some(crate::fir::ExternalCallableId::from_raw(5));
    let source = SamHierarchySource {
        classifiers: [
            (
                crate::types::type_name("test/Base"),
                std::sync::Arc::new(sam_classifier(&[], vec![], vec![base_note])),
            ),
            (
                crate::types::type_name("test/Refined"),
                std::sync::Arc::new(sam_classifier(
                    &[],
                    vec![Ty::obj("test/Base")],
                    vec![refined_note],
                )),
            ),
            (
                crate::types::type_name("test/Child"),
                std::sync::Arc::new(sam_classifier(
                    &[],
                    vec![Ty::obj("test/Base"), Ty::obj("test/Refined")],
                    vec![apply],
                )),
            ),
        ]
        .into_iter()
        .collect(),
    };
    let signature = semantic_sam_signature(&source, Ty::obj("test/Child")).unwrap();
    assert_eq!(
        signature.default_methods,
        vec![SamMethodFrame {
            declaration: Some(SamMethodDeclaration::External(
                crate::fir::ExternalCallableId::from_raw(22)
            )),
            parameters: vec![],
            result: Ty::String,
            answers_function_invoke: false,
        }]
    );
}

#[test]
fn sam_dispatch_retains_erased_parent_and_effective_default_without_selecting_its_body() {
    let formal = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
    let mut parent = abstract_generic_member("apply", vec![formal], formal);
    parent.external_identity = Some(crate::fir::ExternalCallableId::from_raw(3));
    let mut child = abstract_generic_member("apply", vec![Ty::Int], Ty::Int);
    child.external_identity = Some(crate::fir::ExternalCallableId::from_raw(5));
    let mut default = LibraryMember::new("note".into(), vec![], Ty::String, String::new());
    default.external_identity = Some(crate::fir::ExternalCallableId::from_raw(9));
    let mut factory = LibraryMember::new("factory".into(), vec![], Ty::String, String::new());
    factory.external_identity = Some(crate::fir::ExternalCallableId::from_raw(13));
    factory.set_is_classifier_static(true);
    let source = SamHierarchySource {
        classifiers: [
            (
                crate::types::type_name("test/Parent"),
                std::sync::Arc::new(sam_classifier(&["T"], vec![], vec![parent])),
            ),
            (
                crate::types::type_name("test/Child"),
                std::sync::Arc::new(sam_classifier(
                    &[],
                    vec![Ty::obj_args("test/Parent", &[Ty::Int])],
                    vec![child, default, factory],
                )),
            ),
        ]
        .into_iter()
        .collect(),
    };
    let signature = semantic_sam_signature(&source, Ty::obj("test/Child")).unwrap();
    assert_eq!(
        signature.dispatch_methods,
        vec![
            SamMethodFrame {
                declaration: Some(SamMethodDeclaration::External(
                    crate::fir::ExternalCallableId::from_raw(5)
                )),
                parameters: vec![Ty::Int],
                result: Ty::Int,
                answers_function_invoke: false,
            },
            SamMethodFrame {
                declaration: Some(SamMethodDeclaration::External(
                    crate::fir::ExternalCallableId::from_raw(3)
                )),
                parameters: vec![formal],
                result: formal,
                answers_function_invoke: false,
            },
        ]
    );
    assert_eq!(signature.overridden_results, vec![formal]);
    assert_eq!(
        signature.default_methods,
        vec![SamMethodFrame {
            declaration: Some(SamMethodDeclaration::External(
                crate::fir::ExternalCallableId::from_raw(9)
            )),
            parameters: vec![],
            result: Ty::String,
            answers_function_invoke: false,
        }]
    );
}

#[test]
fn direct_object_method_requirement_uses_the_existing_checked_sam_rule() {
    let mut object = abstract_generic_member("toString", vec![], Ty::String);
    object.external_identity = Some(crate::fir::ExternalCallableId::from_raw(71));
    let mut ordinary = abstract_generic_member("toString", vec![Ty::Int], Ty::String);
    ordinary.external_identity = Some(crate::fir::ExternalCallableId::from_raw(73));
    let source = SamHierarchySource {
        classifiers: [
            (
                crate::types::type_name("test/ObjectMethod"),
                std::sync::Arc::new(sam_classifier(&[], vec![], vec![object])),
            ),
            (
                crate::types::type_name("test/Ordinary"),
                std::sync::Arc::new(sam_classifier(&[], vec![], vec![ordinary])),
            ),
        ]
        .into_iter()
        .collect(),
    };
    let selected = semantic_sam_signature(&source, Ty::obj("test/ObjectMethod")).unwrap();
    assert!(selected.requires_object_dispatch);
    assert_eq!(
        selected.declaration,
        Some(SamMethodDeclaration::External(
            crate::fir::ExternalCallableId::from_raw(71)
        ))
    );
    assert!(
        !semantic_sam_signature(&source, Ty::obj("test/Ordinary"))
            .unwrap()
            .requires_object_dispatch
    );
}

#[test]
fn enhanced_java_sam_parameter_spells_its_non_null_argument() {
    let bound = Ty::platform_nullable(Ty::obj("kotlin/Any"));
    let consumer = sam_classifier(
        &["T", "U"],
        Vec::new(),
        vec![abstract_generic_member(
            "accept",
            vec![Ty::ty_param("T", bound), Ty::ty_param("U", bound)],
            Ty::Unit,
        )],
    );
    let source = SamHierarchySource {
        classifiers: [(
            crate::types::type_name("test/Bi"),
            std::sync::Arc::new(consumer),
        )]
        .into_iter()
        .collect(),
    };
    let signature =
        semantic_sam_signature(&source, Ty::obj_args("test/Bi", &[Ty::String, Ty::Int]))
            .expect("applied Java SAM");
    assert!(signature.params.iter().all(|parameter| {
        parameter.is_platform_nullable() && parameter.spells_enhanced_flexible()
    }));
    assert_eq!(
        Ty::fun(signature.params, Ty::Unit).source_name(),
        "(String, Int) -> Unit"
    );
}

#[test]
fn flexible_java_sam_parameter_spells_a_rigid_argument() {
    let bound = Ty::nullable(Ty::obj("kotlin/Any"));
    let consumer = sam_classifier(
        &["T", "U"],
        Vec::new(),
        vec![abstract_generic_member(
            "accept",
            vec![
                Ty::platform_nullable(Ty::ty_param("T", bound)),
                Ty::platform_nullable(Ty::ty_param("U", bound)),
            ],
            Ty::Unit,
        )],
    );
    let source = SamHierarchySource {
        classifiers: [(
            crate::types::type_name("test/FlexibleBi"),
            std::sync::Arc::new(consumer),
        )]
        .into_iter()
        .collect(),
    };
    let signature = semantic_sam_signature(
        &source,
        Ty::obj_args("test/FlexibleBi", &[Ty::String, Ty::Int]),
    )
    .expect("applied Java SAM");
    assert_eq!(
        Ty::fun(signature.params.clone(), Ty::Unit).source_name(),
        "(String, Int) -> Unit"
    );
    assert!(signature
        .params
        .iter()
        .all(|parameter| parameter.is_platform_nullable()));
    let flexible = semantic_sam_signature(
        &source,
        Ty::obj_args(
            "test/FlexibleBi",
            &[
                Ty::platform_nullable(Ty::String),
                Ty::platform_nullable(Ty::Int),
            ],
        ),
    )
    .expect("an already flexible argument stays flexible");
    assert_eq!(
        Ty::fun(flexible.params, Ty::Unit).source_name(),
        "(String!, Int!) -> Unit"
    );
}

fn applied_sam_source(classifiers: Vec<(&str, LibraryType)>) -> SamHierarchySource {
    SamHierarchySource {
        classifiers: classifiers
            .into_iter()
            .map(|(name, classifier)| {
                (
                    crate::types::type_name(name),
                    std::sync::Arc::new(classifier),
                )
            })
            .collect(),
    }
}

#[test]
fn sam_interface_view_applies_supertype_arguments_and_keeps_its_own_type_parameters() {
    let bound = Ty::nullable(Ty::obj("kotlin/Any"));
    let element = Ty::ty_param("T", bound);
    let base = sam_classifier(
        &["I", "O"],
        Vec::new(),
        vec![abstract_generic_member(
            "apply",
            vec![Ty::ty_param("I", bound)],
            Ty::ty_param("O", bound),
        )],
    );
    // `fun interface Child : Base<Int, Int>` fixes the arguments; `Mapper<T> : Base<T, T>` leaves
    // its own parameter open whatever instantiation a call site names.
    let child = sam_classifier(
        &[],
        vec![Ty::obj_args("test/Base", &[Ty::Int, Ty::Int])],
        Vec::new(),
    );
    let mapper = sam_classifier(
        &["T"],
        vec![Ty::obj_args("test/Base", &[element, element])],
        Vec::new(),
    );
    let source = applied_sam_source(vec![
        ("test/Base", base),
        ("test/Child", child),
        ("test/Mapper", mapper),
    ]);

    let child = semantic_sam_signature(&source, Ty::obj("test/Child"))
        .expect("the inherited abstract declaration is the SAM");
    assert_eq!(child.declared_params, [Ty::ty_param("I", bound)]);
    assert_eq!(child.declared_ret, Ty::ty_param("O", bound));
    assert_eq!(child.interface_params, [Ty::Int]);
    assert_eq!(child.interface_ret, Ty::Int);

    let mapper = semantic_sam_signature(&source, Ty::obj_args("test/Mapper", &[Ty::String]))
        .expect("the inherited abstract declaration is the SAM");
    assert_eq!(mapper.params, [Ty::String]);
    assert_eq!(mapper.ret, Ty::String);
    assert_eq!(mapper.interface_params, [element]);
    assert_eq!(mapper.interface_ret, element);
}

#[test]
fn a_function_type_supertype_contributes_one_declaration_with_the_function_types_own_shape() {
    let bound = Ty::nullable(Ty::obj("kotlin/Any"));
    let parameter = Ty::ty_param("P1", bound);
    let result = Ty::ty_param("R", bound);
    let mut function = sam_classifier(&["P1", "R"], vec![Ty::obj("kotlin/Function")], Vec::new());
    function.callable_signature = Some(Ty::fun(vec![parameter], result));
    // `fun interface F : (Int) -> Int` carries the callable shape of its function supertype, which
    // is not a second declaration: the one `invoke` is `Function1`'s, erased to its type parameters.
    let mut interface = sam_classifier(
        &[],
        vec![Ty::obj_args("kotlin/Function1", &[Ty::Int, Ty::Int])],
        Vec::new(),
    );
    interface.callable_signature = Some(Ty::fun(vec![Ty::Int], Ty::Int));
    let source = applied_sam_source(vec![("kotlin/Function1", function), ("test/F", interface)]);

    let signature = semantic_sam_signature(&source, Ty::obj("test/F"))
        .expect("the function type's invoke is the SAM");
    assert_eq!(signature.method, "invoke");
    assert_eq!(
        signature.declaration,
        Some(SamMethodDeclaration::FunctionTypeInvoke)
    );
    assert_eq!(signature.params, [Ty::Int]);
    assert_eq!(signature.ret, Ty::Int);
    assert_eq!(signature.declared_params, [parameter]);
    assert_eq!(signature.declared_ret, result);
    assert_eq!(signature.interface_params, [Ty::Int]);
    assert_eq!(signature.interface_ret, Ty::Int);
    assert_eq!(
        signature
            .dispatch_methods
            .iter()
            .map(|frame| (frame.declaration, frame.parameters.clone(), frame.result))
            .collect::<Vec<_>>(),
        vec![(
            Some(SamMethodDeclaration::FunctionTypeInvoke),
            vec![parameter],
            result
        )]
    );
}
