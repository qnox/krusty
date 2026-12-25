use super::*;

fn member(
    owner: &str,
    rank: u32,
    params: Vec<Ty>,
    role: Option<crate::types::SemanticCallRole>,
) -> crate::libraries::FunctionInfo {
    let mut callable = crate::libraries::LibraryCallable::library(
        crate::types::type_name(owner),
        "operation",
        params,
        Ty::String,
        Ty::String,
        "()Ljava/lang/String;",
    );
    callable.semantic_role = role;
    let mut function = crate::libraries::FunctionInfo::plain(
        crate::libraries::FnKind::Member,
        Some(Ty::obj(owner)),
        callable,
    );
    function.receiver_rank = rank;
    function
}

#[test]
fn an_override_inherits_its_declarations_semantic_role() {
    use crate::types::SemanticCallRole::KotlinAnyToString;

    let mut functions = FunctionSet {
        overloads: vec![
            member("sample/Derived", 0, Vec::new(), None),
            member("kotlin/Any", 1, Vec::new(), Some(KotlinAnyToString)),
        ],
    };
    let edges = OverrideEdges::of_family(
        &crate::libraries::EmptySymbolSource,
        &functions.overloads,
        None,
    );
    inherit_overridden_semantic_roles(&mut functions, &edges);

    assert_eq!(
        functions.overloads[0].callable.semantic_role,
        Some(KotlinAnyToString)
    );
}

fn dependency(
    owner: &str,
    rank: u32,
    params: Vec<Ty>,
    identity: u32,
) -> crate::libraries::FunctionInfo {
    let mut function = member(owner, rank, params, None);
    function.callable.external_identity = Some(crate::fir::ExternalCallableId::from_raw(identity));
    function
}

#[test]
fn an_override_records_the_exact_declaration_it_overrides() {
    let mut functions = FunctionSet {
        overloads: vec![
            dependency("sample/Derived", 0, Vec::new(), 0),
            dependency("sample/Base", 1, Vec::new(), 1),
            dependency("kotlin/Any", 2, Vec::new(), 2),
        ],
    };
    let edges = OverrideEdges::of_family(
        &crate::libraries::EmptySymbolSource,
        &functions.overloads,
        None,
    );
    record_overridden_declarations(&mut functions, &edges);

    let identity = |owner: &str| crate::types::OverriddenDeclaration {
        owner: crate::types::type_name(owner),
        name: "operation".into(),
        receiver: None,
        params: Box::new([]),
        ret: Ty::String,
    };
    assert_eq!(
        &*functions.overloads[0].callable.overridden_declarations,
        &[identity("sample/Base"), identity("kotlin/Any")]
    );
    assert_eq!(
        &*functions.overloads[1].callable.overridden_declarations,
        &[identity("kotlin/Any")]
    );
    assert!(
        functions.overloads[2]
            .callable
            .overridden_declarations
            .is_empty(),
        "the root declaration overrides nothing"
    );
}

#[test]
fn a_same_named_overload_records_no_overridden_declaration() {
    let mut functions = FunctionSet {
        overloads: vec![
            dependency("sample/Derived", 0, vec![Ty::Int], 0),
            dependency("kotlin/Any", 1, Vec::new(), 1),
        ],
    };
    let edges = OverrideEdges::of_family(
        &crate::libraries::EmptySymbolSource,
        &functions.overloads,
        None,
    );
    record_overridden_declarations(&mut functions, &edges);

    assert!(functions.overloads[0]
        .callable
        .overridden_declarations
        .is_empty());
}

#[test]
fn a_different_overload_does_not_borrow_an_inherited_role() {
    use crate::types::SemanticCallRole::KotlinAnyToString;

    let mut functions = FunctionSet {
        overloads: vec![
            member("sample/Derived", 0, vec![Ty::Int], None),
            member("kotlin/Any", 1, Vec::new(), Some(KotlinAnyToString)),
        ],
    };
    let edges = OverrideEdges::of_family(
        &crate::libraries::EmptySymbolSource,
        &functions.overloads,
        None,
    );
    inherit_overridden_semantic_roles(&mut functions, &edges);

    assert_eq!(functions.overloads[0].callable.semantic_role, None);
}

#[test]
fn callable_kind_is_part_of_an_override_input_shape() {
    let source = crate::libraries::EmptySymbolSource;
    let member = member("sample/Owner", 0, Vec::new(), None);
    let mut top_level = member.clone();
    top_level.kind = crate::libraries::FnKind::TopLevel;
    top_level.receiver = None;

    assert!(function_input_shapes_match(&source, &member, &member));
    assert!(!function_input_shapes_match(&source, &member, &top_level));
    assert!(!function_input_shapes_match(&source, &top_level, &member));
}

#[test]
fn declared_override_inputs_match_the_inherited_classifier_in_one_direction() {
    let source = crate::libraries::EmptySymbolSource;
    let kotlin = crate::types::type_name("kotlin/concurrent/atomics/AtomicReference");
    let inherited = member(
        "sample/KotlinBase",
        1,
        vec![Ty::obj_args_name(kotlin, &[Ty::Int])],
        None,
    );
    let raw = Ty::platform_nullable(Ty::obj_args(
        "java/util/concurrent/atomic/AtomicReference",
        &[Ty::raw_projection(Ty::platform_nullable(Ty::obj(
            "kotlin/Any",
        )))],
    ));
    let mut implementation = member("sample/JavaDerived", 0, vec![raw], None);
    assert!(!function_override_input_slots_match(
        &source,
        &inherited,
        &implementation,
    ));

    implementation.override_inputs = Some(vec![Some(kotlin)].into_boxed_slice());
    assert!(function_override_input_slots_match(
        &source,
        &inherited,
        &implementation,
    ));
    // The inherited side never matches through its own override inputs.
    assert!(!function_override_input_slots_match(
        &source,
        &implementation,
        &inherited,
    ));

    implementation.override_inputs = Some(
        vec![Some(crate::types::type_name(
            "kotlin/concurrent/atomics/AtomicInt",
        ))]
        .into_boxed_slice(),
    );
    assert!(!function_override_input_slots_match(
        &source,
        &inherited,
        &implementation,
    ));
}

#[test]
fn provider_override_slot_matches_opaque_inputs_but_not_callable_kind() {
    let source = crate::libraries::EmptySymbolSource;
    let slot = |owner| crate::libraries::ProviderOverrideSlot::new(owner, 17_u8);
    let mut inherited = member("sample/Interface", 1, vec![Ty::String], None);
    inherited.provider_override_slot = Some(slot(inherited.callable.owner));
    let mut implementation = member(
        "sample/Implementation",
        0,
        vec![Ty::obj("kotlin/Any")],
        None,
    );
    implementation.provider_override_slot = Some(slot(implementation.callable.owner));

    assert!(function_override_input_slots_match(
        &source,
        &inherited,
        &implementation,
    ));

    implementation.kind = crate::libraries::FnKind::TopLevel;
    assert!(!function_override_input_slots_match(
        &source,
        &inherited,
        &implementation,
    ));
}

#[test]
fn generic_result_covariance_compares_declaration_variables_by_ordinal() {
    let generic = |formal: &str| {
        let bound = Ty::nullable(Ty::obj("kotlin/Any"));
        let result = Ty::ty_param(formal, bound);
        let mut function = member("sample/Owner", 0, vec![result], None);
        function.callable.ret = result;
        function.generic_sig = Some(crate::libraries::GenericSig {
            formals: vec![crate::types::TyParamName::new(formal)],
            formal_bounds: vec![Vec::new()],
            receiver: None,
            params: vec![result],
            ret: result,
            return_policy: crate::libraries::GenericReturnPolicy::Exact,
        });
        function
    };
    let inherited = generic("T");
    let implementation = generic("U");

    assert!(function_result_refines(
        &crate::libraries::EmptySymbolSource,
        &implementation,
        &inherited,
    ));
    assert!(function_result_refines(
        &crate::libraries::EmptySymbolSource,
        &inherited,
        &implementation,
    ));
}

#[test]
fn override_input_shape_includes_context_and_suspend() {
    let source = crate::libraries::EmptySymbolSource;
    let shape = |context_count, suspend| OverrideInputShape {
        params: &[],
        receiver: None,
        formals: &[],
        formal_bounds: &[],
        context_count,
        suspend,
    };

    assert!(override_input_shapes_match(
        &source,
        shape(1, true),
        shape(1, true),
    ));
    assert!(!override_input_shapes_match(
        &source,
        shape(1, true),
        shape(0, true),
    ));
    assert!(!override_input_shapes_match(
        &source,
        shape(1, true),
        shape(1, false),
    ));
}

#[test]
fn override_input_shape_includes_type_parameter_bounds() {
    let source = crate::libraries::EmptySymbolSource;
    let formals = [crate::types::TyParamName::new("S")];
    let param = [Ty::ty_param("S", Ty::nullable(Ty::obj("kotlin/Any")))];
    let wide = [vec![Ty::obj("app/Shape")]];
    let narrow = [vec![Ty::obj("app/Circle")]];
    let implicit = [Vec::new()];
    let explicit_top = [vec![Ty::nullable(Ty::obj("kotlin/Any"))]];
    let shape = |formal_bounds| OverrideInputShape {
        params: &param,
        receiver: None,
        formals: &formals,
        formal_bounds,
        context_count: 0,
        suspend: false,
    };

    assert!(override_input_shapes_match(
        &source,
        shape(&wide),
        shape(&wide),
    ));
    assert!(!override_input_shapes_match(
        &source,
        shape(&wide),
        shape(&narrow),
    ));
    assert!(override_input_shapes_match(
        &source,
        shape(&implicit),
        shape(&explicit_top),
    ));
}

struct HierarchyClassifiers {
    classifiers: crate::fx_hash::HashMap<TypeName, Arc<crate::libraries::LibraryType>>,
}

impl SymbolSource for HierarchyClassifiers {
    fn classifier(&self, internal: TypeName) -> Option<Arc<crate::libraries::LibraryType>> {
        self.classifiers.get(&internal).cloned()
    }
}

fn suspend_candidate(
    owner: &str,
    rank: u32,
    is_abstract: bool,
    external_identity: Option<u32>,
    declared_ret: Option<Ty>,
) -> crate::libraries::FunctionInfo {
    let mut function = member(owner, rank, Vec::new(), None);
    function.flags.suspend = true;
    function.flags.is_abstract = is_abstract;
    function.callable.suspend = true;
    function.callable.is_abstract = is_abstract;
    function.callable.external_identity =
        external_identity.map(crate::fir::ExternalCallableId::from_raw);
    function.callable.declared_ret = declared_ret;
    function
}

fn hierarchy_type(supertypes: Vec<&str>) -> Arc<crate::libraries::LibraryType> {
    let mut classifier = crate::libraries::LibraryType::declaration_header();
    classifier.is_kotlin = true;
    classifier.supertypes = supertypes
        .into_iter()
        .map(crate::types::type_name)
        .collect::<Vec<_>>()
        .into();
    Arc::new(classifier)
}

#[test]
fn dependency_suspend_ignores_unrelated_sibling_without_declared_ret() {
    let source = HierarchyClassifiers {
        classifiers: [
            (
                crate::types::type_name("sample/CurrentClass"),
                hierarchy_type(vec!["dep/Base", "current/SiblingInterface"]),
            ),
            (crate::types::type_name("dep/Base"), hierarchy_type(vec![])),
            (
                crate::types::type_name("current/SiblingInterface"),
                hierarchy_type(vec![]),
            ),
        ]
        .into_iter()
        .collect(),
    };
    let mut functions = FunctionSet {
        overloads: vec![
            suspend_candidate("dep/Base", 1, false, Some(1), Some(Ty::String)),
            suspend_candidate("current/SiblingInterface", 1, true, None, None),
        ],
    };
    let inherited = InheritedDeclarations::of_family(&source, &functions.overloads);
    inherit_overridden_results(&source, &mut functions, &inherited);

    assert!(functions.overloads[0]
        .callable
        .overridden_results
        .is_empty());
}

#[test]
fn dependency_suspend_inherits_declared_ret_only_from_declared_supertypes() {
    let super_ret = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
    let source = HierarchyClassifiers {
        classifiers: [
            (
                crate::types::type_name("dep/Impl"),
                hierarchy_type(vec!["dep/Super"]),
            ),
            (crate::types::type_name("dep/Super"), hierarchy_type(vec![])),
            (
                crate::types::type_name("current/SiblingInterface"),
                hierarchy_type(vec![]),
            ),
        ]
        .into_iter()
        .collect(),
    };
    let mut functions = FunctionSet {
        overloads: vec![
            suspend_candidate("dep/Impl", 1, false, Some(1), Some(Ty::String)),
            suspend_candidate("dep/Super", 1, true, Some(2), Some(super_ret)),
            suspend_candidate("current/SiblingInterface", 1, true, None, None),
        ],
    };
    let inherited = InheritedDeclarations::of_family(&source, &functions.overloads);
    inherit_overridden_results(&source, &mut functions, &inherited);

    assert_eq!(
        &*functions.overloads[0].callable.overridden_results,
        &[super_ret]
    );
    assert!(functions.overloads[1]
        .callable
        .overridden_results
        .is_empty());
}

#[test]
fn dependency_suspend_ignores_non_suspend_candidate_in_same_slot() {
    let source = HierarchyClassifiers {
        classifiers: [
            (
                crate::types::type_name("dep/Derived"),
                hierarchy_type(vec!["dep/Base"]),
            ),
            (crate::types::type_name("dep/Base"), hierarchy_type(vec![])),
        ]
        .into_iter()
        .collect(),
    };
    let mut non_suspend = member("dep/Base", 1, vec![Ty::Int], None);
    non_suspend.default_values = vec![Some(crate::libraries::DefaultValue::Int(1))];
    let mut suspend_override =
        suspend_candidate("dep/Derived", 0, false, Some(1), Some(Ty::String));
    suspend_override.callable.params = vec![Ty::Int];
    suspend_override.callable.declared_ret = Some(Ty::String);

    let mut functions = FunctionSet {
        overloads: vec![suspend_override, non_suspend],
    };
    let inherited = InheritedDeclarations::of_family(&source, &functions.overloads);
    inherit_overridden_results(&source, &mut functions, &inherited);

    assert!(functions.overloads[0]
        .callable
        .overridden_results
        .is_empty());
}

#[test]
fn suspend_and_nonsuspend_members_do_not_share_inherited_slots() {
    let source = HierarchyClassifiers {
        classifiers: ["sample/Iface", "sample/BaseClass"]
            .into_iter()
            .map(|name| (crate::types::type_name(name), hierarchy_type(vec![])))
            .collect(),
    };

    let mut non_suspend_iface = member("sample/Iface", 1, vec![Ty::Int], None);
    non_suspend_iface.flags.is_abstract = true;
    non_suspend_iface.callable.ret = Ty::obj("sample/ResultSuper");
    non_suspend_iface.call_sig.param_defaults = vec![true].into();
    non_suspend_iface.call_sig.required = 0;
    non_suspend_iface.default_values = vec![Some(crate::libraries::DefaultValue::Int(7))];

    let mut dep_suspend = member("sample/BaseClass", 2, vec![Ty::Int], None);
    dep_suspend.flags.is_abstract = false;
    dep_suspend.flags.suspend = true;
    dep_suspend.callable.suspend = true;
    dep_suspend.callable.ret = Ty::obj("sample/ResultSub");
    dep_suspend.callable.external_identity = Some(crate::fir::ExternalCallableId::from_raw(2));
    dep_suspend.callable.declared_ret = Some(Ty::obj("sample/ResultSub"));
    dep_suspend.call_sig.param_defaults = Vec::new().into();
    dep_suspend.call_sig.required = 1;
    dep_suspend.default_values = vec![None];

    let mut set = FunctionSet {
        overloads: vec![non_suspend_iface, dep_suspend],
    };
    normalize_inherited_member_functions_with_family(&source, &mut set, None);
    assert_eq!(set.overloads.len(), 2);
    let suspend_member = set
        .overloads
        .iter()
        .find(|function| function.flags.suspend)
        .expect("suspend member kept separate");
    assert!(suspend_member.callable.overridden_results.is_empty());
    assert_eq!(suspend_member.call_sig.required, 1);
}

#[test]
fn dependency_suspend_override_inherits_suspend_function_declared_result() {
    let suspend_fn1 = crate::types::type_name("kotlin/coroutines/SuspendFunction1");
    let mut action_ty = crate::libraries::LibraryType::declaration_header();
    action_ty.kind = crate::libraries::TypeKind::Class;
    action_ty.supertypes = vec!["kotlin/coroutines/SuspendFunction1".to_string()].into();

    let mut suspend_fn_ty = crate::libraries::LibraryType::declaration_header();
    suspend_fn_ty.kind = crate::libraries::TypeKind::Interface;

    let mut classifiers = crate::fx_hash::HashMap::default();
    classifiers.insert(
        crate::types::type_name("sample/DepAction"),
        std::sync::Arc::new(action_ty),
    );
    classifiers.insert(suspend_fn1, std::sync::Arc::new(suspend_fn_ty));
    let source = HierarchyClassifiers { classifiers };

    let r_param = Ty::ty_param("R", Ty::nullable(Ty::obj("kotlin/Any")));
    let mut synthetic_invoke = member(
        "kotlin/coroutines/SuspendFunction1",
        1,
        vec![Ty::String],
        None,
    );
    synthetic_invoke.flags.is_abstract = true;
    synthetic_invoke.flags.suspend = true;
    synthetic_invoke.callable.suspend = true;
    synthetic_invoke.callable.ret = Ty::obj("sample/ResultSub");
    synthetic_invoke.callable.declared_ret = Some(r_param);

    let mut dep_invoke = member("sample/DepAction", 0, vec![Ty::String], None);
    dep_invoke.flags.is_abstract = false;
    dep_invoke.flags.suspend = true;
    dep_invoke.callable.suspend = true;
    dep_invoke.callable.ret = Ty::obj("sample/ResultSub");
    dep_invoke.callable.external_identity = Some(crate::fir::ExternalCallableId::from_raw(3));
    dep_invoke.callable.declared_ret = Some(Ty::obj("sample/ResultSub"));

    let mut set = FunctionSet {
        overloads: vec![dep_invoke, synthetic_invoke],
    };
    normalize_inherited_member_functions_with_family(&source, &mut set, None);
    assert_eq!(set.overloads.len(), 1);
    assert_eq!(
        set.overloads[0].callable.overridden_results.as_ref(),
        [r_param]
    );
}

struct HierarchyTestSource(
    crate::fx_hash::HashMap<TypeName, std::sync::Arc<crate::libraries::LibraryType>>,
);

impl SymbolSource for HierarchyTestSource {
    fn classifier(&self, owner: TypeName) -> Option<std::sync::Arc<crate::libraries::LibraryType>> {
        self.0.get(&owner).cloned()
    }
}

fn hierarchy_test_source() -> HierarchyTestSource {
    let mut classifiers = crate::fx_hash::HashMap::default();
    for (name, kind, superclass) in [
        ("sample/Iface", crate::libraries::TypeKind::Interface, None),
        ("sample/BaseClass", crate::libraries::TypeKind::Class, None),
        (
            "sample/MidAbstractClass",
            crate::libraries::TypeKind::Class,
            Some("sample/BaseClass"),
        ),
        (
            "sample/ResultSuper",
            crate::libraries::TypeKind::Interface,
            None,
        ),
        (
            "sample/ResultSub",
            crate::libraries::TypeKind::Class,
            Some("sample/ResultSuper"),
        ),
    ] {
        let mut ty = crate::libraries::LibraryType::declaration_header();
        ty.kind = kind;
        if let Some(superclass) = superclass {
            ty.supertypes = vec![superclass.to_string()].into();
        }
        classifiers.insert(crate::types::type_name(name), std::sync::Arc::new(ty));
    }
    HierarchyTestSource(classifiers)
}

#[test]
fn inherited_concrete_class_member_implements_shallower_abstract_interface_member() {
    let source = hierarchy_test_source();

    let typed_member = |owner: &str, rank: u32, ret: Ty, is_abstract: bool| {
        let mut fn_info = member(owner, rank, Vec::new(), None);
        fn_info.callable.ret = ret;
        fn_info.flags.is_abstract = is_abstract;
        fn_info
    };

    let interface_member = typed_member("sample/Iface", 1, Ty::obj("sample/ResultSuper"), true);
    let concrete_super = typed_member("sample/BaseClass", 2, Ty::obj("sample/ResultSub"), false);

    // Concrete superclass member shadows shallower abstract interface member regardless of
    // collection order, without requiring a provider override slot.
    let mut forward = FunctionSet {
        overloads: vec![interface_member.clone(), concrete_super.clone()],
    };
    retain_covariant_inherited_overrides(&source, &mut forward, None);
    assert_eq!(forward.overloads.len(), 1);
    assert_eq!(
        forward.overloads[0].callable.owner,
        crate::types::type_name("sample/BaseClass")
    );

    let mut reverse = FunctionSet {
        overloads: vec![concrete_super.clone(), interface_member.clone()],
    };
    retain_covariant_inherited_overrides(&source, &mut reverse, None);
    assert_eq!(reverse.overloads.len(), 1);
    assert_eq!(
        reverse.overloads[0].callable.owner,
        crate::types::type_name("sample/BaseClass")
    );

    // A shallower abstract class still re-abstracts a deeper concrete superclass member.
    let abstract_mid = typed_member(
        "sample/MidAbstractClass",
        1,
        Ty::obj("sample/ResultSub"),
        true,
    );
    let mut reabstracted = FunctionSet {
        overloads: vec![abstract_mid, concrete_super],
    };
    retain_covariant_inherited_overrides(&source, &mut reabstracted, None);
    assert_eq!(reabstracted.overloads.len(), 1);
    assert_eq!(
        reabstracted.overloads[0].callable.owner,
        crate::types::type_name("sample/MidAbstractClass")
    );

    // A concrete superclass member with a non-refining return type must not shadow a narrower
    // abstract interface member.
    let wide_concrete = typed_member("sample/BaseClass", 2, Ty::obj("kotlin/Any"), false);
    let mut interface_wins = FunctionSet {
        overloads: vec![interface_member.clone(), wide_concrete],
    };
    retain_covariant_inherited_overrides(&source, &mut interface_wins, None);
    assert_eq!(interface_wins.overloads.len(), 1);
    assert_eq!(
        interface_wins.overloads[0].callable.owner,
        crate::types::type_name("sample/Iface")
    );

    let unrelated_concrete =
        typed_member("sample/BaseClass", 2, Ty::obj("sample/OtherResult"), false);
    let mut incomparable = FunctionSet {
        overloads: vec![interface_member, unrelated_concrete],
    };
    retain_covariant_inherited_overrides(&source, &mut incomparable, None);
    assert_eq!(incomparable.overloads.len(), 2);

    // When the interface overrides a class (such as `kotlin/Any`), the interface override wins
    // rather than being shadowed by the deeper concrete superclass method.
    let any_member = typed_member("kotlin/Any", 1, Ty::Boolean, false);
    let iface_overriding_any = typed_member("sample/Iface", 0, Ty::Boolean, true);
    for overloads in [
        vec![iface_overriding_any.clone(), any_member.clone()],
        vec![any_member, iface_overriding_any],
    ] {
        let mut set = FunctionSet { overloads };
        retain_covariant_inherited_overrides(&source, &mut set, None);
        assert_eq!(set.overloads.len(), 1);
        assert_eq!(
            set.overloads[0].callable.owner,
            crate::types::type_name("sample/Iface")
        );
    }
}

#[test]
fn inherited_concrete_class_member_keeps_shallower_interface_defaults() {
    let source = hierarchy_test_source();

    let mut interface_member = member("sample/Iface", 1, vec![Ty::Int], None);
    interface_member.callable.ret = Ty::obj("sample/ResultSuper");
    interface_member.flags.is_abstract = true;
    interface_member.call_sig.param_defaults = vec![true].into();
    interface_member.call_sig.required = 0;
    interface_member.default_values = vec![Some(crate::libraries::DefaultValue::Int(1))];

    // Match metadata-provider compaction (empty default bitmap on the concrete override).
    let mut concrete_super = member("sample/BaseClass", 2, vec![Ty::Int], None);
    concrete_super.callable.ret = Ty::obj("sample/ResultSub");
    concrete_super.flags.is_abstract = false;
    concrete_super.call_sig.param_defaults = Vec::new().into();
    concrete_super.call_sig.required = 1;
    concrete_super.default_values = vec![None];

    for overloads in [
        vec![interface_member.clone(), concrete_super.clone()],
        vec![concrete_super, interface_member],
    ] {
        let mut set = FunctionSet { overloads };
        normalize_inherited_member_functions_with_family(&source, &mut set, None);
        assert_eq!(set.overloads.len(), 1);
        assert_eq!(
            set.overloads[0].callable.owner,
            crate::types::type_name("sample/BaseClass")
        );
        assert_eq!(set.overloads[0].call_sig.param_defaults.as_slice(), [true]);
        assert_eq!(set.overloads[0].call_sig.required, 0);
    }
}

#[test]
fn inherited_nested_classifier_path_resolves_direct_suffixes_and_stops_at_missing_segments() {
    use crate::types::type_name;

    let child = type_name("test/Child");
    let base = type_name("test/Base");
    let dir_base = type_name("test/DirBase");
    let base_dir = type_name("test/Base$Dir");
    let base_dir_sub = type_name("test/Base$Dir$Sub");
    let base_dir_sub_deep = type_name("test/Base$Dir$Sub$Deep");
    let left = type_name("test/Left");
    let right = type_name("test/Right");

    struct SuffixSource {
        base_dir: TypeName,
        base_dir_sub: TypeName,
        base_dir_sub_deep: TypeName,
        dir_base: TypeName,
    }

    impl SymbolSource for SuffixSource {
        fn classifier_symbols(
            &self,
            namespace: crate::symbol_source::SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
            let classifier_name = match (namespace, name) {
                (crate::symbol_source::SymbolNamespace::Classifier(owner), "Sub")
                    if owner == self.base_dir =>
                {
                    Some(self.base_dir_sub)
                }
                (crate::symbol_source::SymbolNamespace::Classifier(owner), "Deep")
                    if owner == self.base_dir_sub =>
                {
                    Some(self.base_dir_sub_deep)
                }
                (crate::symbol_source::SymbolNamespace::Classifier(owner), "OnlyInDirBase")
                    if owner == self.dir_base =>
                {
                    Some(type_name("test/DirBase$OnlyInDirBase"))
                }
                _ => None,
            };
            std::sync::Arc::new(crate::libraries::ClassifierFacet {
                classifier_name,
                ..Default::default()
            })
        }
    }

    let suffix_source = SuffixSource {
        base_dir,
        base_dir_sub,
        base_dir_sub_deep,
        dir_base,
    };

    let resolve = |spelling: &str, root: TypeName| {
        inherited_nested_classifier_path(
            spelling,
            vec![root],
            |owner| {
                if owner == child {
                    vec![base]
                } else if owner == base_dir {
                    vec![dir_base]
                } else {
                    Vec::new()
                }
            },
            |candidate| {
                matches!(
                    candidate,
                    c if c == base_dir
                        || c == type_name("test/Left$Clash")
                        || c == type_name("test/Right$Clash")
                )
            },
            &suffix_source,
        )
    };

    assert_eq!(
        resolve("Dir", child),
        InheritedNestedClassifierPath::Found(base_dir)
    );
    assert_eq!(
        resolve("Dir.Sub", child),
        InheritedNestedClassifierPath::Found(base_dir_sub)
    );
    assert_eq!(
        resolve("Dir.Sub.Deep", child),
        InheritedNestedClassifierPath::Found(base_dir_sub_deep)
    );
    assert_eq!(
        resolve("Dir.OnlyInDirBase", child),
        InheritedNestedClassifierPath::MissingSegment("OnlyInDirBase".to_string())
    );
    assert_eq!(
        resolve("Missing.Sub", child),
        InheritedNestedClassifierPath::NotFound
    );
    assert_eq!(
        inherited_nested_classifier_path(
            "Clash.Sub",
            vec![left, right],
            |_| Vec::new(),
            |candidate| {
                candidate == type_name("test/Left$Clash")
                    || candidate == type_name("test/Right$Clash")
            },
            &suffix_source,
        ),
        InheritedNestedClassifierPath::Ambiguous
    );
}

#[test]
fn retain_covariant_inherited_overrides_merges_unrelated_abstract_siblings_across_depths() {
    use crate::fir::DeclarationId;
    use crate::libraries::{FakeOverrideSibling, LibraryType, TypeKind};
    use crate::types::type_name;

    let mut classifiers = crate::fx_hash::HashMap::default();
    for (name, kind, supertypes) in [
        ("test/IA", TypeKind::Interface, vec![]),
        ("test/IB", TypeKind::Interface, vec![]),
        ("test/ResultSuper", TypeKind::Interface, vec![]),
        (
            "test/ResultSub",
            TypeKind::Interface,
            vec!["test/ResultSuper"],
        ),
    ] {
        let mut ty = LibraryType::declaration_header();
        ty.kind = kind;
        ty.supertypes = supertypes
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
            .into();
        classifiers.insert(type_name(name), std::sync::Arc::new(ty));
    }
    let source = HierarchyTestSource(classifiers);

    let abstract_member = |owner: &str, rank: u32, ret: Ty, decl: u32| {
        let mut fn_info = member(owner, rank, Vec::new(), None);
        fn_info.callable.ret = ret;
        fn_info.flags.is_abstract = true;
        fn_info.stable_declaration = Some(DeclarationId::from_raw(decl));
        fn_info
    };

    let ia_same = abstract_member("test/IA", 1, Ty::obj("test/ResultSuper"), 1);
    let ib_same = abstract_member("test/IB", 1, Ty::obj("test/ResultSub"), 2);
    for overloads in [
        vec![ia_same.clone(), ib_same.clone()],
        vec![ib_same.clone(), ia_same.clone()],
    ] {
        let mut set = FunctionSet { overloads };
        retain_covariant_inherited_overrides(&source, &mut set, None);
        assert_eq!(set.overloads.len(), 1);
        assert_eq!(set.overloads[0].callable.owner, type_name("test/IB"));
        assert_eq!(
            set.overloads[0].fake_override_siblings.as_ref(),
            [FakeOverrideSibling::Module(DeclarationId::from_raw(1))]
        );
    }

    // Unequal depths: `IE2 : IWrapB, IA` (`IA` rank 1, `IB` rank 2) and `IF1 : IWrapA, IB`
    // (`IB` rank 1, `IA` rank 2) both collapse to `IB` while keeping `IA` as a sibling.
    let ia_shallow = abstract_member("test/IA", 1, Ty::obj("test/ResultSuper"), 1);
    let ib_deep = abstract_member("test/IB", 2, Ty::obj("test/ResultSub"), 2);
    for overloads in [
        vec![ia_shallow.clone(), ib_deep.clone()],
        vec![ib_deep.clone(), ia_shallow.clone()],
    ] {
        let mut set = FunctionSet { overloads };
        retain_covariant_inherited_overrides(&source, &mut set, None);
        assert_eq!(set.overloads.len(), 1);
        assert_eq!(set.overloads[0].callable.owner, type_name("test/IB"));
        assert_eq!(
            set.overloads[0].fake_override_siblings.as_ref(),
            [FakeOverrideSibling::Module(DeclarationId::from_raw(1))]
        );
    }

    // An inferred intersection (`intersection_parts = Some(...)`) has no single owner for a
    // fake override, so unrelated abstract members stay separate without sibling merging.
    let parts = [Ty::obj("test/IA"), Ty::obj("test/IB")];
    let mut intersection = FunctionSet {
        overloads: vec![ia_shallow, ib_deep],
    };
    retain_covariant_inherited_overrides(&source, &mut intersection, Some(&parts));
    assert_eq!(intersection.overloads.len(), 2);
    assert!(intersection
        .overloads
        .iter()
        .all(|over| over.fake_override_siblings.is_empty()));
}

#[test]
fn property_override_input_slots_match_distinguishes_extension_receivers() {
    let source = crate::libraries::EmptySymbolSource;
    let member_ext = |owner: &str, receiver: Ty| -> crate::libraries::PropertyInfo {
        let owner_name = crate::types::type_name(owner);
        crate::libraries::PropertyInfo {
            name: "tag".to_string(),
            kind: crate::libraries::PropKind::MemberExtension,
            receiver: Some(receiver),
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals: Vec::new(),
            ty: Ty::String,
            context_count: 0,
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter: crate::libraries::LibraryCallable::library(
                owner_name,
                "getTag",
                vec![receiver],
                Ty::String,
                Ty::String,
                "(Ljava/lang/Object;)Ljava/lang/String;",
            ),
            setter: None,
            setter_visibility: crate::types::Visibility::Public,
            setter_parameter_name: None,
            is_const: false,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: false,
            accessor_availability: Default::default(),
            is_final: false,
            visibility: crate::types::Visibility::Public,
            owner: owner_name,
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: crate::libraries::PropertyProducer::KotlinAccessor,
            read_stability: Default::default(),
            stores_backing_field: false,
            return_value_status: None,
        }
    };
    let on_int = member_ext("sample/Base", Ty::Int);
    let impl_int = member_ext("sample/Impl", Ty::Int);
    let impl_string = member_ext("sample/Impl", Ty::String);
    let mut plain_member = impl_int.clone();
    plain_member.kind = crate::libraries::PropKind::Member;
    plain_member.receiver = Some(Ty::obj("sample/Impl"));

    assert!(property_override_input_slots_match(
        &source, &on_int, &impl_int
    ));
    assert!(!property_override_input_slots_match(
        &source,
        &on_int,
        &impl_string
    ));
    assert!(!property_override_input_slots_match(
        &source,
        &on_int,
        &plain_member
    ));
}
