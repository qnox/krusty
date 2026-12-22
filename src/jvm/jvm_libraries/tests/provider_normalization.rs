use super::JvmLibraries;
use crate::symbol_source::SymbolNamespace;
use crate::types::{type_name, Ty};

#[test]
fn string_comparison_keeps_its_jvm_call_and_publishes_its_language_role() {
    let stdlib = crate::toolchain::stdlib_jar().expect("selected reference stdlib");
    let jdk = crate::toolchain::jdk_modules().expect("selected reference JDK modules");
    let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![
        stdlib, jdk,
    ])));
    let declarations =
        crate::symbol_resolver::declared_member_callables(&libraries, Ty::String, "compareTo");
    let [comparison] = declarations.functions() else {
        panic!(
            "expected one declared String comparison, got {}",
            declarations.functions().len()
        )
    };
    let callable = &comparison.callable;
    assert_eq!(
        callable.semantic_role,
        Some(crate::types::SemanticCallRole::KotlinStringCompareTo)
    );
    assert_eq!(callable.compiler_intrinsic, None);
    assert_eq!(
        callable.member_realization,
        crate::libraries::MemberRealization::Dispatch
    );
    assert_eq!(callable.owner, type_name("java/lang/String"));
    assert_eq!(callable.physical_name(), "compareTo");
    assert_eq!(callable.descriptor, "(Ljava/lang/String;)I");
    assert_eq!(callable.params, [Ty::String]);
    assert_eq!(callable.ret, Ty::Int);
}

#[test]
fn stdlib_kclass_name_getters_carry_the_class_name_operation() {
    use crate::libraries::{ClassNameKind, CompilerIntrinsic};
    let stdlib = crate::toolchain::stdlib_jar().expect("selected reference stdlib");
    let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![stdlib])));
    for (name, kind) in [
        ("simpleName", ClassNameKind::Simple),
        ("qualifiedName", ClassNameKind::Qualified),
    ] {
        let properties = crate::symbol_resolver::declared_member_callables(
            &libraries,
            Ty::obj("kotlin/reflect/KClass"),
            name,
        )
        .properties()
        .to_vec();
        assert_eq!(properties.len(), 1, "{name}");
        let property = &properties[0];
        assert_eq!(
            property.getter.compiler_intrinsic,
            Some(CompilerIntrinsic::ClassName(kind)),
            "{name}: kind={:?} receiver={:?} formals={} ctx={} setter={} const={} ty={:?} \
             getter_params={} getter_ctx={} gsig_formals={:?} gsig_params={:?} gsig_ret={:?} \
             gsig_recv={:?} source_recv={:?} iface={} abs={} ret={:?} suspend={}",
            property.kind,
            property.receiver,
            property.formals.len(),
            property.context_count,
            property.setter.is_some(),
            property.is_const,
            property.ty,
            property.getter.params.len(),
            property.getter.context_count,
            property
                .getter
                .generic_sig
                .as_ref()
                .map(|signature| signature.formals.len()),
            property
                .getter
                .generic_sig
                .as_ref()
                .map(|signature| signature.params.len()),
            property
                .getter
                .generic_sig
                .as_ref()
                .map(|signature| signature.ret),
            property
                .getter
                .generic_sig
                .as_ref()
                .and_then(|signature| signature.receiver),
            property.getter.source_receiver,
            property.getter.owner_is_interface,
            property.getter.is_abstract,
            property.getter.ret,
            property.getter.suspend,
        );
    }
}

fn initialized_libraries(classpath: std::sync::Arc<super::Classpath>) -> JvmLibraries {
    JvmLibraries::new(classpath).expect("JVM provider initialization")
}

#[test]
fn list_storage_plans_use_the_selected_stdlib_and_its_array_list_alias() {
    use crate::libraries::{CompilerIntrinsic, ListStorageConstruction};
    let stdlib = crate::toolchain::stdlib_jar().expect("selected reference stdlib");
    let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![stdlib])));
    for (name, expected) in [
        ("emptyList", &[ListStorageConstruction::ReadonlyEmpty][..]),
        (
            "listOf",
            &[
                ListStorageConstruction::ReadonlyEmpty,
                ListStorageConstruction::ReadonlySingleton,
                ListStorageConstruction::ReadonlyPacked,
            ][..],
        ),
        (
            "mutableListOf",
            &[
                ListStorageConstruction::MutableEmpty,
                ListStorageConstruction::MutablePacked,
            ][..],
        ),
        (
            "arrayListOf",
            &[
                ListStorageConstruction::MutableEmpty,
                ListStorageConstruction::MutablePacked,
            ][..],
        ),
    ] {
        let symbols = libraries.symbols(
            SymbolNamespace::Package(type_name("kotlin/collections")),
            name,
        );
        let functions = symbols.callables.functions();
        assert_eq!(functions.len(), expected.len(), "{name} overloads");
        for &plan in expected {
            assert_eq!(
                functions
                    .iter()
                    .filter(|f| f.callable.compiler_intrinsic
                        == Some(CompilerIntrinsic::ListStorageConstruction(plan)))
                    .count(),
                1,
                "{name} {plan:?}: {:?}",
                functions
                    .iter()
                    .map(|f| (
                        &f.generic_sig,
                        &f.call_sig,
                        f.flags,
                        f.kind,
                        f.receiver,
                        f.callable.compiler_intrinsic
                    ))
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn a_dependency_closed_range_lookalike_keeps_its_body() {
    let directory = std::env::temp_dir().join(format!(
        "krusty-provider-range-origin-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let internal = "kotlin/ranges/DependencyRangesKt";
    let descriptor = "(Lkotlin/ranges/IntRange;C)Z";
    let function = crate::metadata::builder::FnMeta {
        spellings: crate::spelling::DeclaredSpellings::default(),
        annotations: Default::default(),
        decl_order: 0,
        jvm_name: None,
        name: "contains".to_string(),
        params: vec![("value".to_string(), Ty::Char)],
        ret: Ty::Boolean,
        receiver: Some(Ty::obj("kotlin/ranges/IntRange")),
        param_modifiers: Vec::new(),
        suspend: false,
        jvm_desc: Some(descriptor.to_string()),
        contract: None,
        inline: false,
        has_function_typed_parameter: false,
        operator: true,
        infix: false,
        tailrec: false,
        return_value_status: Default::default(),
        companion: false,
        type_params: Vec::new(),
        semantic_type_params: Vec::new(),
        type_param_bounds: Vec::new(),
        context_count: 0,
        context_parameter_kinds: Vec::new(),
        vararg_index: None,
        visibility: crate::types::Visibility::Public,
        param_annotations: Vec::new(),
        no_infer_params: Vec::new(),
    };
    let (d1, d2) =
        crate::metadata::builder::build_package(&[function], &[], &[], (None, &[]), true);
    let mut writer = crate::jvm::classfile::ClassWriter::new(internal, "java/lang/Object");
    let mut body = crate::jvm::classfile::CodeBuilder::new(2);
    body.push_int(0, &mut writer);
    body.ireturn();
    writer.add_method(
        crate::jvm::classfile::ACC_PUBLIC
            | crate::jvm::classfile::ACC_STATIC
            | crate::jvm::classfile::ACC_FINAL,
        "contains",
        descriptor,
        &body,
    );
    writer.set_kotlin_metadata(
        2,
        crate::jvm::classfile::MetadataStamp {
            version: [2, 2, 0],
            pre_release: false,
        },
        48,
        &crate::metadata::encoding::bytes_to_strings(&d1),
        &d2,
    );
    let path = directory.join(format!("{internal}.class"));
    std::fs::create_dir_all(path.parent().expect("package")).expect("create package");
    std::fs::write(&path, writer.finish()).expect("write dependency facade");

    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![directory.clone()]),
    ));
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("kotlin/ranges")),
        "contains",
    );
    let contains = symbols
        .callables
        .functions()
        .iter()
        .find(|function| {
            function.receiver == Some(Ty::obj("kotlin/ranges/IntRange"))
                && function.callable.params == [Ty::obj("kotlin/ranges/IntRange"), Ty::Char]
        })
        .expect("dependency extension");
    assert_eq!(contains.callable.compiler_intrinsic, None);

    drop(symbols);
    drop(libraries);
    std::fs::remove_dir_all(directory).expect("remove dependency facade");
}

#[test]
fn a_foreign_alias_cannot_change_the_stdlib_list_storage_plan() {
    use crate::libraries::{CompilerIntrinsic, ListStorageConstruction};
    use crate::metadata::builder::{TypeAliasFormalMeta, TypeAliasMeta};
    let directory = std::env::temp_dir().join(format!(
        "krusty-storage-alias-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let foreign = type_name("fixture/ForeignList");
    let alias = TypeAliasMeta {
        name: "ArrayList".into(),
        formals: vec![TypeAliasFormalMeta {
            source_name: "E".into(),
            semantic_name: "E".into(),
        }],
        expansion: Ty::obj_args_name(
            foreign,
            &[Ty::ty_param("E", Ty::nullable(Ty::obj("kotlin/Any")))],
        ),
        visibility: crate::types::Visibility::Public,
        expansion_spelling: Default::default(),
        decl_order: 0,
        nested: false,
    };
    let (d1, d2) = crate::metadata::builder::build_package(&[], &[], &[alias], (None, &[]), true);
    let internal = "kotlin/collections/ForeignAliasesKt";
    let mut writer = crate::jvm::classfile::ClassWriter::new(internal, "java/lang/Object");
    writer.set_kotlin_metadata(
        2,
        crate::jvm::classfile::MetadataStamp {
            version: [2, 2, 0],
            pre_release: false,
        },
        48,
        &crate::metadata::encoding::bytes_to_strings(&d1),
        &d2,
    );
    let path = directory.join(format!("{internal}.class"));
    std::fs::create_dir_all(path.parent().expect("package")).expect("create foreign alias package");
    std::fs::write(&path, writer.finish()).expect("write foreign alias");
    let identity = type_name("kotlin/collections/ArrayList");
    let foreign_only = super::Classpath::new(vec![directory.clone()]);
    assert!(foreign_only
        .paired_stdlib_type_alias_expansion(identity)
        .is_none());
    let stdlib = crate::toolchain::stdlib_jar().expect("selected reference stdlib");
    let classpath = std::sync::Arc::new(super::Classpath::new(vec![directory.clone(), stdlib]));
    assert_eq!(
        classpath
            .paired_stdlib_type_alias_expansion(identity)
            .expect("the selected stdlib alias")
            .declaration_name
            .as_deref()
            .cloned(),
        Some(crate::types::ClassifierDeclarationName::TopLevel {
            package: type_name("kotlin/collections"),
            name: "ArrayList".into(),
        })
    );
    assert_eq!(
        classpath
            .type_alias_expansion(identity)
            .expect("ordinary alias lookup")
            .target,
        foreign
    );
    let libraries = initialized_libraries(classpath);
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("kotlin/collections")),
        "arrayListOf",
    );
    let functions = symbols.callables.functions();
    assert_eq!(functions.len(), 2);
    for plan in [
        ListStorageConstruction::MutableEmpty,
        ListStorageConstruction::MutablePacked,
    ] {
        assert_eq!(
            functions
                .iter()
                .filter(|f| f.callable.compiler_intrinsic
                    == Some(CompilerIntrinsic::ListStorageConstruction(plan)))
                .count(),
            1,
            "{plan:?}"
        );
    }
    drop(symbols);
    drop(libraries);
    drop(foreign_only);
    std::fs::remove_dir_all(directory).expect("remove owned foreign alias fixture");
}

fn required_closed_range_contains_roles(
    libraries: &JvmLibraries,
) -> Vec<Option<crate::libraries::CompilerIntrinsic>> {
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("kotlin/ranges")),
        "contains",
    );
    let functions = symbols.callables.functions();
    [
        (Ty::obj("kotlin/ranges/IntRange"), Ty::Long),
        (Ty::obj("kotlin/ranges/LongRange"), Ty::Int),
        (
            Ty::obj_args("kotlin/ranges/ClosedRange", &[Ty::Float]),
            Ty::Double,
        ),
        (
            Ty::obj_args("kotlin/ranges/ClosedRange", &[Ty::Double]),
            Ty::Float,
        ),
    ]
    .into_iter()
    .map(|(receiver, value)| {
        functions
            .iter()
            .find(|function| {
                function.generic_sig.as_ref().is_some_and(|signature| {
                    signature.receiver == Some(receiver) && signature.params == [value]
                })
            })
            .unwrap_or_else(|| panic!("missing {receiver:?}.contains({value:?})"))
            .callable
            .compiler_intrinsic
    })
    .collect()
}

/// The role of the builtin `String?.plus(Any?)` extension.
fn nullable_string_plus_role(
    libraries: &JvmLibraries,
) -> Option<crate::libraries::CompilerIntrinsic> {
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("kotlin")), "plus");
    let functions = symbols.callables.functions();
    let [plus] = functions
        .iter()
        .filter(|function| function.receiver == Some(Ty::nullable(Ty::String)))
        .collect::<Vec<_>>()[..]
    else {
        panic!("expected one String?.plus");
    };
    plus.callable.compiler_intrinsic
}

/// A build tool's stdlib has its repository file name and no Kotlin distribution beside it. Its
/// builtins are still the compiler's: `kotlin.plus` has no JVM class to call.
#[test]
fn a_repository_named_stdlib_owns_its_builtins() {
    let Some(stdlib) = crate::toolchain::stdlib_jar() else {
        return;
    };
    let directory = std::env::temp_dir().join(format!(
        "krusty-provider-repository-stdlib-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).expect("create repository directory");
    let repository_stdlib = directory.join("kotlin-stdlib-2.3.20.jar");
    std::fs::copy(&stdlib, &repository_stdlib).expect("copy stdlib under its repository name");
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![repository_stdlib]),
    ));
    assert_eq!(
        nullable_string_plus_role(&libraries),
        Some(crate::libraries::CompilerIntrinsic::StringPlus)
    );
    drop(libraries);
    std::fs::remove_dir_all(directory).expect("remove repository stdlib");
}

#[test]
fn selected_stdlib_builtins_publish_range_contains_but_an_earlier_copy_does_not() {
    let Some(stdlib) = crate::toolchain::stdlib_jar() else {
        return;
    };
    let trusted = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib.clone()]),
    ));
    assert_eq!(
        required_closed_range_contains_roles(&trusted),
        vec![Some(crate::libraries::CompilerIntrinsic::ClosedRangeContains); 4],
        "the exact mixed numeric stdlib overloads carry the intrinsic role"
    );
    assert_eq!(
        nullable_string_plus_role(&trusted),
        Some(crate::libraries::CompilerIntrinsic::StringPlus)
    );

    let directory = std::env::temp_dir().join(format!(
        "krusty-provider-builtins-origin-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).expect("create dependency directory");
    let dependency = directory.join("dependency.jar");
    std::fs::copy(&stdlib, &dependency).expect("copy stdlib as an ordinary dependency");

    // Pair the real common declarations with an otherwise empty selected stdlib. The earlier exact
    // stdlib copy supplies both physical facades and .kotlin_builtins declarations, but its ordinary
    // dependency name must keep every one of those declarations untrusted.
    let paired = directory.join("paired");
    std::fs::create_dir_all(&paired).expect("create paired stdlib directory");
    let selected_stdlib = paired.join("kotlin-stdlib.jar");
    zip::ZipWriter::new(std::fs::File::create(&selected_stdlib).expect("create empty stdlib"))
        .finish()
        .expect("finish empty stdlib");
    let common_name = "kotlin-stdlib-wasm-js.klib";
    let common = stdlib.parent().expect("stdlib directory").join(common_name);
    let paired_common = paired.join(common_name);
    std::fs::hard_link(&common, &paired_common)
        .or_else(|_| std::fs::copy(&common, &paired_common).map(|_| ()))
        .expect("pair the selected stdlib with common declarations");

    let shadowed = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![dependency, selected_stdlib]),
    ));
    assert_eq!(
        required_closed_range_contains_roles(&shadowed),
        vec![None; 4],
        "an earlier full stdlib copy has identical declarations but no selected-stdlib authority"
    );
    assert_eq!(
        nullable_string_plus_role(&shadowed),
        None,
        "an earlier stdlib copy's builtins have no selected-stdlib authority"
    );

    drop(shadowed);
    std::fs::remove_dir_all(directory).expect("remove copied builtins");
}

#[test]
fn paired_stdlib_enum_entries_keeps_its_exact_common_role_through_symbols() {
    let Some(stdlib) = crate::toolchain::stdlib_jar() else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib]),
    ));
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("kotlin/enums")),
        "enumEntries",
    );
    let exact = symbols
        .callables
        .functions()
        .iter()
        .find(|function| {
            function.flags.reified
                && function.flags.inline == crate::libraries::InlineKind::MustInline
                && function
                    .generic_sig
                    .as_ref()
                    .is_some_and(|signature| signature.params.is_empty())
        })
        .expect("zero-argument inline enumEntries");
    assert_eq!(
        exact.callable.compiler_intrinsic,
        Some(crate::libraries::CompilerIntrinsic::EnumEntries)
    );
}

/// Classpath records are shared across worker compilations, but `@SinceKotlin` filtering belongs to
/// one provider's API version. An older compile must not leave its narrower normalized view behind.
#[test]
fn an_older_api_compile_does_not_narrow_a_later_one_on_the_same_classpath() {
    let Some(stdlib) = crate::toolchain::stdlib_jar() else {
        return;
    };
    fn set_value_receivers(libraries: &JvmLibraries) -> Vec<Ty> {
        let symbols = libraries.symbols(SymbolNamespace::Package(type_name("kotlin")), "setValue");
        let mut receivers: Vec<Ty> = symbols
            .callables
            .functions()
            .iter()
            .filter_map(|function| function.receiver)
            .collect();
        receivers.sort_by_key(|receiver| format!("{receiver:?}"));
        receivers
    }
    let shared = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib.clone()]));
    let older = set_value_receivers(
        &initialized_libraries(shared.clone())
            .with_api_version(crate::language_version::LanguageVersion::new(1, 3)),
    );
    let current_after_older = set_value_receivers(&initialized_libraries(shared));
    let current_alone = set_value_receivers(&initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib]),
    )));

    assert!(
        older.len() < current_alone.len(),
        "API 1.3 withholds the @SinceKotlin(\"1.4\") property-reference setValue: {older:?}"
    );
    assert_eq!(current_after_older, current_alone);
}

#[test]
fn physical_object_superclass_is_semantic_any_before_receiver_selection() {
    let directory = std::env::temp_dir().join(format!(
        "krusty-provider-root-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let internal = "probe/provider6044/Leaf";
    let path = directory.join(format!("{internal}.class"));
    std::fs::create_dir_all(path.parent().expect("package")).expect("create package");
    let bytes = crate::jvm::classfile::ClassWriter::new(internal, "java/lang/Object").finish();
    std::fs::write(&path, bytes).expect("write class");

    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![directory.clone()]),
    ));
    let leaf = type_name(internal);
    let any = crate::types::wk::any();
    let classifier = libraries
        .classifier_record(leaf)
        .expect("synthetic Java classifier");
    assert_eq!(
        classifier.supertypes.iter_ids().collect::<Vec<_>>(),
        vec![any]
    );
    assert_eq!(classifier.supertype_templates, vec![Ty::obj_name(any)]);
    assert_eq!(
        crate::symbol_resolver::ReceiverMro::new(&libraries, Ty::obj_name(leaf))
            .rank(&libraries, Ty::obj_name(any)),
        Some(1),
        "semantic Any must be a declared MRO rung, not the universal fallback"
    );

    drop(libraries);
    std::fs::remove_dir_all(directory).expect("remove provider-root directory");
}

fn zero_arg_clone_owners(
    libraries: &JvmLibraries,
    owner: crate::types::TypeName,
) -> Vec<crate::types::TypeName> {
    let selected =
        crate::symbol_resolver::members_in_hierarchy(libraries, Ty::obj_name(owner), "clone");
    let overloads = match selected {
        crate::libraries::Callables::Functions(functions)
        | crate::libraries::Callables::Both { functions, .. } => functions.overloads,
        crate::libraries::Callables::None | crate::libraries::Callables::Properties(_) => {
            Vec::new()
        }
    };
    overloads
        .into_iter()
        .filter(|function| function.callable.params.is_empty())
        .map(|function| {
            assert_eq!(function.visibility, crate::types::Visibility::Protected);
            assert!(!function.flags.is_final);
            assert!(!function.flags.is_abstract);
            function.callable.owner
        })
        .collect()
}

#[test]
fn erased_top_clone_realizes_object_but_not_semantic_any() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    let object_owner = crate::types::wk::java_object();
    let any = crate::types::wk::any();
    let object_classifier = libraries
        .classifier_record(object_owner)
        .expect("java.lang.Object");
    assert!(
        object_classifier
            .supertypes
            .iter_ids()
            .any(|supertype| crate::types::same(supertype, any)),
        "Object's semantic superclass must stay kotlin/Any"
    );
    assert!(
        !object_classifier
            .supertypes
            .iter_ids()
            .any(|supertype| crate::types::same(supertype, object_owner)),
        "Object must not publish itself as a semantic supertype"
    );
    for classifier in [object_owner, type_name("kotlin/Cloneable")] {
        assert_eq!(
            zero_arg_clone_owners(&libraries, classifier),
            vec![object_owner],
            "protected clone on {}",
            classifier.render()
        );
    }
    // kotlin.Any's scope is its Kotlin declaration: kotlinc exposes none of java.lang.Object's
    // other members (`clone`, `getClass`, `wait`) on it.
    assert_eq!(
        zero_arg_clone_owners(&libraries, any),
        Vec::<crate::types::TypeName>::new(),
        "kotlin/Any declares no clone"
    );
}

#[test]
fn concrete_java_collection_keeps_its_kotlin_interface_faces() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    let list = libraries
        .classifier_record(type_name("kotlin/collections/List"))
        .expect("Kotlin List classifier");
    assert_eq!(
        list.mapped_collection,
        Some(crate::types::MappedCollection {
            kind: crate::types::CollectionKind::List,
            mutable: false,
        }),
        "the semantic collection face must cross the provider boundary"
    );
    let classifier = libraries
        .classifier_record(type_name("java/util/ArrayList"))
        .expect("ArrayList classifier");
    assert!(
        classifier
            .supertypes
            .contains("kotlin/collections/MutableList"),
        "ArrayList supertypes: {:?}",
        classifier.supertypes
    );
}

#[test]
fn mapped_any_equals_publishes_its_semantic_role() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    let selected = crate::symbol_resolver::members_in_hierarchy(
        &libraries,
        Ty::obj_name(crate::types::wk::any()),
        "equals",
    );
    let overloads = match selected {
        crate::libraries::Callables::Functions(functions)
        | crate::libraries::Callables::Both { functions, .. } => functions.overloads,
        crate::libraries::Callables::None | crate::libraries::Callables::Properties(_) => {
            Vec::new()
        }
    };
    assert_eq!(overloads.len(), 1);
    let equals = &overloads[0];
    assert_eq!(equals.callable.owner, type_name("java/lang/Object"));
    assert_eq!(
        equals.callable.declaration_owner,
        Some(crate::types::SemanticCallableOwner::Classifier(
            crate::types::wk::any()
        ))
    );
    assert_eq!(
        equals.semantic_params().as_ref(),
        &[Ty::nullable(Ty::obj_name(crate::types::wk::any()))]
    );
    assert_eq!(equals.callable.ret, Ty::Boolean);
    assert!(equals.callable.external_identity.is_some());
    assert_eq!(
        equals.callable.semantic_role,
        Some(crate::types::SemanticCallRole::KotlinAnyEquals)
    );
}

#[test]
fn comparable_compare_to_publishes_its_semantic_role() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    let selected = crate::symbol_resolver::members_in_hierarchy(
        &libraries,
        Ty::obj_name(crate::types::wk::comparable()),
        "compareTo",
    );
    let overloads = match selected {
        crate::libraries::Callables::Functions(functions)
        | crate::libraries::Callables::Both { functions, .. } => functions.overloads,
        crate::libraries::Callables::None | crate::libraries::Callables::Properties(_) => {
            Vec::new()
        }
    };
    assert_eq!(overloads.len(), 1);
    assert_eq!(
        overloads[0].callable.semantic_role, None,
        "Comparable's operation is known by its declaration, not by a role"
    );
}

#[test]
fn reflection_declarations_publish_their_semantic_roles() {
    let Some(stdlib) = crate::toolchain::stdlib_jar() else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib]),
    ));

    let callable_declarations = libraries.declared_callables_for(
        Ty::obj("kotlin/reflect/KCallable"),
        "name",
        &[],
        &[],
        &super::AccessorInventory::default(),
    );
    let callable = callable_declarations
        .properties()
        .first()
        .expect("KCallable.name");
    assert_eq!(
        callable.getter.semantic_role,
        Some(crate::types::SemanticCallRole::KotlinCallableReferenceName)
    );

    let property = crate::symbol_resolver::members_in_hierarchy(
        &libraries,
        Ty::obj_args("kotlin/reflect/KProperty1", &[Ty::String, Ty::Int]),
        "get",
    );
    let get = property.functions().first().expect("KProperty1.get(T)");
    assert_eq!(
        get.callable.semantic_role,
        Some(crate::types::SemanticCallRole::KotlinPropertyReferenceGet(
            1
        ))
    );

    let mutable = crate::symbol_resolver::members_in_hierarchy(
        &libraries,
        Ty::obj_args("kotlin/reflect/KMutableProperty1", &[Ty::String, Ty::Int]),
        "set",
    );
    let set = mutable
        .functions()
        .first()
        .expect("KMutableProperty1.set(T, V)");
    assert_eq!(
        set.callable.semantic_role,
        Some(crate::types::SemanticCallRole::KotlinPropertyReferenceSet(
            1
        ))
    );
}

#[test]
fn kotlin_property_accessors_publish_their_exact_method_annotations() {
    use crate::metadata::class_builder::{
        ClassTail, JvmClassSignatures, JvmPropertySignature, PropMeta,
    };
    use crate::types::Visibility;

    let directory = std::env::temp_dir().join(format!(
        "krusty-accessor-annotations-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let owner = type_name("fixture/AnnotatedAccessors");
    let property = |name: &str| PropMeta {
        name: name.into(),
        ty: Ty::Int,
        context_params: vec![],
        spellings: Default::default(),
        is_var: true,
        visibility: Visibility::Public,
        has_constant: false,
        is_const: false,
        modifiers: crate::ir::IrPropertyModifiers {
            declared_getter: true,
            declared_setter: true,
            ..Default::default()
        },
        setter_visibility: Visibility::Public,
        return_value_status: Default::default(),
        tparam: None,
        receiver: None,
        type_params: vec![],
        setter_parameter_name: None,
        annotations: Default::default(),
        field_annotations: Default::default(),
        accessor_annotations: Default::default(),
        companion: false,
    };
    let (d1, d2) = crate::metadata::class_builder::build_class(
        &crate::metadata::class_id::ResolvedClassId::declared(
            owner,
            type_name("fixture"),
            &["AnnotatedAccessors"],
        ),
        &[],
        &[
            property("p"),
            property("plain"),
            property("missing"),
            property("half"),
        ],
        &[],
        &[],
        &ClassTail::default(),
        &JvmClassSignatures {
            properties: vec![
                JvmPropertySignature {
                    getter: Some(("readSlot".into(), "()I".into())),
                    setter: Some(("writeSlot".into(), "(I)V".into())),
                    synthetic_method: Some(("propertyMarker".into(), "()V".into())),
                    ..Default::default()
                },
                JvmPropertySignature {
                    getter: Some(("readPlain".into(), "()I".into())),
                    setter: Some(("writePlain".into(), "(I)V".into())),
                    ..Default::default()
                },
                JvmPropertySignature {
                    getter: Some(("missingRead".into(), "()I".into())),
                    setter: Some(("missingWrite".into(), "(I)V".into())),
                    ..Default::default()
                },
                JvmPropertySignature {
                    getter: Some(("readHalf".into(), "()I".into())),
                    setter: Some(("missingWrite".into(), "(I)V".into())),
                    ..Default::default()
                },
            ],
            ..Default::default()
        },
    )
    .expect("class metadata");
    let mut writer =
        crate::jvm::classfile::ClassWriter::new("fixture/AnnotatedAccessors", "java/lang/Object");
    for (name, descriptor) in [
        ("readSlot", "()I"),
        ("readSlot", "(I)I"),
        ("readPlain", "()I"),
        ("readHalf", "()I"),
    ] {
        let mut body = crate::jvm::classfile::CodeBuilder::new(2);
        body.push_int(0, &mut writer);
        body.ireturn();
        writer.add_method(crate::jvm::classfile::ACC_PUBLIC, name, descriptor, &body);
    }
    for (name, descriptor) in [
        ("writeSlot", "(I)V"),
        ("writePlain", "(I)V"),
        ("propertyMarker", "()V"),
    ] {
        let mut body = crate::jvm::classfile::CodeBuilder::new(2);
        body.ret_void();
        writer.add_method(crate::jvm::classfile::ACC_PUBLIC, name, descriptor, &body);
    }
    for (name, descriptor, annotation) in [
        ("readSlot", "()I", "Lfixture/Read;"),
        ("readSlot", "(I)I", "Lfixture/Decoy;"),
        ("writeSlot", "(I)V", "Lfixture/Write;"),
        ("propertyMarker", "()V", "Lfixture/PropertyOnly;"),
    ] {
        writer.add_method_visible_marker_annotation(name, descriptor, annotation);
    }
    writer.set_kotlin_metadata(
        1,
        crate::jvm::classfile::MetadataStamp {
            version: [2, 2, 0],
            pre_release: false,
        },
        48,
        &crate::metadata::encoding::bytes_to_strings(&d1),
        &d2,
    );
    let path = directory.join("fixture/AnnotatedAccessors.class");
    std::fs::create_dir_all(path.parent().expect("package")).expect("package directory");
    std::fs::write(&path, writer.finish()).expect("dependency class");
    for classifier_first in [false, true] {
        let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![
            directory.clone(),
        ])));
        if classifier_first {
            assert!(crate::symbol_source::SymbolSource::classifier(&libraries, owner).is_some());
        }
        for (name, expected_getter, expected_setter) in [
            (
                "p",
                vec![type_name("fixture/Read")],
                vec![type_name("fixture/Write")],
            ),
            ("plain", vec![], vec![]),
        ] {
            let declarations = crate::symbol_resolver::declared_member_callables(
                &libraries,
                Ty::obj_name(owner),
                name,
            );
            let [property] = declarations.properties() else {
                panic!("one property declaration: {name}")
            };
            let setter = property.setter.as_ref().expect("mutable property");
            assert_eq!(
                property.getter.annotations, expected_getter,
                "getter {name}; classifier_first={classifier_first}"
            );
            assert_eq!(
                setter.annotations, expected_setter,
                "setter {name}; classifier_first={classifier_first}"
            );
            for (accessor, expected) in [
                (&property.getter, &expected_getter),
                (setter.as_ref(), &expected_setter),
            ] {
                let id = accessor.external_identity.expect("exact accessor identity");
                let selected = libraries
                    .cp
                    .external_callable(id)
                    .expect("published accessor fact");
                assert_eq!(
                    &selected.callable.annotations, expected,
                    "exact selected identity retains the same annotations"
                );
            }
        }
    }
    let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![
        directory.clone(),
    ])));
    let missing = crate::symbol_resolver::declared_member_callables(
        &libraries,
        Ty::obj_name(owner),
        "missing",
    );
    assert!(
        missing.properties().is_empty(),
        "metadata alone cannot publish an unrealized getter as unannotated"
    );
    let half =
        crate::symbol_resolver::declared_member_callables(&libraries, Ty::obj_name(owner), "half");
    let [half] = half.properties() else {
        panic!("the defined getter remains available")
    };
    assert!(
        half.setter.is_none(),
        "metadata alone cannot publish an unrealized setter as unannotated"
    );
    std::fs::remove_dir_all(directory).expect("remove accessor fixture");
}

/// The range helpers a range construction realizes to are Kotlin declarations
/// (`infix fun Int.until(to: Int)`, `operator fun Double.rangeTo(that: Double)`), so they declare
/// the parameters they are built from.
#[test]
fn range_construction_helpers_declare_their_kotlin_parameters() {
    let stdlib = crate::toolchain::stdlib_jar().expect("selected reference stdlib");
    let jdk = crate::toolchain::jdk_modules().expect("selected reference JDK modules");
    let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![
        stdlib, jdk,
    ])));
    let declared = |callable: Option<crate::libraries::LibraryCallable>| {
        callable
            .expect("a range helper")
            .declared_params
            .map(Vec::from)
    };
    for element in [Ty::Int, Ty::Long, Ty::Char, Ty::UInt, Ty::ULong] {
        let construction = libraries
            .range_construction(element, element)
            .expect("a range construction");
        assert_eq!(declared(construction.until), Some(vec![element, element]));
        assert!(construction.through_static.is_none());
    }
    for (lo, hi, expected_descriptor) in [
        (Ty::Byte, Ty::Byte, "(BB)Lkotlin/ranges/IntRange;"),
        (Ty::Short, Ty::Short, "(SS)Lkotlin/ranges/IntRange;"),
        (Ty::Byte, Ty::Short, "(BS)Lkotlin/ranges/IntRange;"),
        (Ty::Int, Ty::Long, "(IJ)Lkotlin/ranges/LongRange;"),
        (Ty::Long, Ty::Byte, "(JB)Lkotlin/ranges/LongRange;"),
    ] {
        let construction = libraries
            .range_construction(lo, hi)
            .expect("a narrow or mixed integral range construction");
        let until = construction.until.expect("an until helper");
        assert_eq!(until.descriptor, expected_descriptor);
        assert_eq!(until.declared_params.map(Vec::from), Some(vec![lo, hi]));
    }
    for (lo, hi, expected_params, expected_descriptor) in [
        (
            Ty::ty_param("T", Ty::Byte),
            Ty::ty_param("T", Ty::Byte),
            vec![Ty::Byte, Ty::Byte],
            "(BB)Lkotlin/ranges/IntRange;",
        ),
        (
            Ty::Int,
            Ty::ty_param("T", Ty::Long),
            vec![Ty::Int, Ty::Long],
            "(IJ)Lkotlin/ranges/LongRange;",
        ),
        (
            Ty::ty_param("T", Ty::Char),
            Ty::ty_param("T", Ty::Char),
            vec![Ty::Char, Ty::Char],
            "(CC)Lkotlin/ranges/CharRange;",
        ),
    ] {
        let construction = libraries
            .range_construction(lo, hi)
            .expect("a bounded type parameter range construction");
        let until = construction.until.expect("an until helper");
        assert_eq!(until.descriptor, expected_descriptor);
        assert_eq!(until.declared_params.map(Vec::from), Some(expected_params));
    }
    for element in [Ty::Double, Ty::Float] {
        let construction = libraries
            .range_construction(element, element)
            .expect("a floating range construction");
        assert!(construction.until.is_none());
        assert_eq!(
            declared(construction.through_static),
            Some(vec![element, element])
        );
    }
}

#[test]
fn an_enum_publishes_each_entry_with_the_annotations_its_field_states() {
    use crate::jvm::classfile::ClassWriter;
    use crate::types::ClassifierFactSource;

    let directory = std::env::temp_dir().join(format!(
        "krusty-enum-entry-annotations-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let named = crate::ir::DeclarationAnnotations::new(vec![crate::ir::RetainedAnnotation {
        retention: crate::types::AnnotationRetention::Runtime,
        annotation: crate::ir::AppliedAnnotation {
            written_order: None,
            internal: type_name("fixture/Wire"),
            values: vec![(
                "value".to_string(),
                crate::ir::AnnoValue::Const(crate::ir::IrConst::String(
                    crate::kt_string::KtString::from("x"),
                )),
            )],
        },
        facts: Default::default(),
    }]);
    let mut writer = ClassWriter::new("fixture/Mode", "java/lang/Enum");
    writer.set_access(0x4031);
    writer.add_field(0x4019, "A", "Lfixture/Mode;");
    writer.add_field(0x4019, "B", "Lfixture/Mode;");
    writer.set_last_field_annotations(&named);
    let path = directory.join("fixture");
    std::fs::create_dir_all(&path).expect("fixture directory");
    std::fs::write(path.join("Mode.class"), writer.finish()).expect("write class");
    let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![
        directory.clone(),
    ])));

    let entries = libraries
        .enum_entries(type_name("fixture/Mode"))
        .expect("an enum's entries");
    std::fs::remove_dir_all(&directory).expect("remove fixture");
    assert_eq!(
        entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.annotations.len()))
            .collect::<Vec<_>>(),
        [("A", 0), ("B", 1)]
    );
    assert_eq!(
        entries[1].annotations[0].annotation,
        type_name("fixture/Wire")
    );
    assert_eq!(libraries.enum_entries(type_name("java/lang/String")), None);
}

#[test]
fn top_level_jvmoverloads_bridges_are_omitted_on_kotlin_facades() {
    use crate::jvm::classfile::{ACC_FINAL, ACC_PUBLIC, ACC_STATIC, ACC_SYNTHETIC};
    use crate::metadata::builder::{build_package, FnMeta};
    use crate::metadata::module::{build_kotlin_module, PackagePart};
    use crate::metadata::DeclaredValueParameter;

    let directory = std::env::temp_dir().join(format!(
        "krusty-top-level-jvmoverloads-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let mut function = FnMeta::plain(
        "makeTag",
        vec![("name".into(), Ty::String), ("active".into(), Ty::Boolean)],
        Ty::String,
    );
    function.param_modifiers = vec![
        DeclaredValueParameter::defaulted(false),
        DeclaredValueParameter::defaulted(true),
    ];
    let (d1, d2) = build_package(&[function], &[], &[], (Some("fixture"), &[]), false);
    let mut writer =
        crate::jvm::classfile::ClassWriter::new("fixture/OverloadsKt", "java/lang/Object");
    writer.set_access(ACC_PUBLIC | ACC_FINAL);
    for (flags, name, descriptor) in [
        (
            ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
            "makeTag",
            "(Ljava/lang/String;Z)Ljava/lang/String;",
        ),
        (
            ACC_PUBLIC | ACC_STATIC | ACC_SYNTHETIC,
            "makeTag$default",
            "(Ljava/lang/String;ZILjava/lang/Object;)Ljava/lang/String;",
        ),
        (
            ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
            "makeTag",
            "(Ljava/lang/String;)Ljava/lang/String;",
        ),
    ] {
        let mut body = crate::jvm::classfile::CodeBuilder::new(4);
        body.aconst_null();
        body.areturn();
        writer.add_method(flags, name, descriptor, &body);
    }
    writer.set_kotlin_metadata(
        2,
        crate::jvm::classfile::MetadataStamp {
            version: [2, 2, 0],
            pre_release: false,
        },
        48,
        &crate::metadata::encoding::bytes_to_strings(&d1),
        &d2,
    );
    let facade = directory.join("fixture/OverloadsKt.class");
    std::fs::create_dir_all(facade.parent().expect("package")).expect("package directory");
    std::fs::write(&facade, writer.finish()).expect("facade class");
    let module = directory.join("META-INF/fixture.kotlin_module");
    std::fs::create_dir_all(module.parent().expect("META-INF")).expect("META-INF");
    std::fs::write(
        &module,
        build_kotlin_module(
            &[("fixture".into(), vec![PackagePart::from("OverloadsKt")])],
            [2, 2, 0],
        ),
    )
    .expect("kotlin_module");

    let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![
        directory.clone(),
    ])));
    let overloads = libraries.top_level_overloads("makeTag", type_name("fixture"));
    std::fs::remove_dir_all(&directory).expect("remove fixture");

    let descriptors = overloads
        .iter()
        .map(|overload| {
            (
                overload.callable.descriptor.as_str(),
                overload.callable.default_call,
                overload.callable.declared_params.as_deref(),
                overload
                    .callable
                    .default_realization
                    .as_deref()
                    .map(|default| default.descriptor.as_str()),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        descriptors,
        vec![(
            "(Ljava/lang/String;Z)Ljava/lang/String;",
            false,
            Some(&[Ty::String, Ty::Boolean][..]),
            Some("(Ljava/lang/String;ZILjava/lang/Object;)Ljava/lang/String;"),
        )]
    );
}

#[test]
fn jvmstatic_object_members_attach_receiverless_default_realization() {
    use crate::jvm::classfile::{ACC_FINAL, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC, ACC_SYNTHETIC};
    use crate::metadata::class_builder::{
        build_class, ClassTail, FnMeta, JvmClassSignatures, JvmFunctionSignature,
    };
    use crate::metadata::DeclaredValueParameter;

    let directory = std::env::temp_dir().join(format!(
        "krusty-jvmstatic-object-defaults-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let mut basic = FnMeta::plain(
        "basic".into(),
        vec![("a".into(), Ty::String), ("b".into(), Ty::String)],
        Ty::String,
    );
    basic.param_modifiers = vec![
        DeclaredValueParameter::defaulted(false),
        DeclaredValueParameter::defaulted(true),
    ];
    let mut overloaded = FnMeta::plain(
        "overloaded".into(),
        vec![("a".into(), Ty::String), ("b".into(), Ty::Boolean)],
        Ty::String,
    );
    overloaded.param_modifiers = vec![
        DeclaredValueParameter::defaulted(false),
        DeclaredValueParameter::defaulted(true),
    ];
    let owner = type_name("fixture/Obj");
    let (d1, d2) = build_class(
        &crate::metadata::class_id::ResolvedClassId::declared(
            owner,
            type_name("fixture"),
            &["Obj"],
        ),
        &[],
        &[],
        &[basic, overloaded],
        &[],
        &ClassTail {
            // Class kind OBJECT (5 << 6) and visibility PUBLIC (3 << 1).
            flags: (5 << 6) | (3 << 1),
            ..ClassTail::default()
        },
        &JvmClassSignatures {
            functions: vec![
                JvmFunctionSignature {
                    name: Some("basic".into()),
                    desc: Some("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;".into()),
                },
                JvmFunctionSignature {
                    name: Some("overloaded".into()),
                    desc: Some("(Ljava/lang/String;Z)Ljava/lang/String;".into()),
                },
            ],
            ..JvmClassSignatures::default()
        },
    )
    .expect("object metadata encodes cleanly");

    let mut writer = crate::jvm::classfile::ClassWriter::new("fixture/Obj", "java/lang/Object");
    writer.set_access(ACC_PUBLIC | ACC_FINAL);
    writer.add_field(
        ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
        "INSTANCE",
        "Lfixture/Obj;",
    );
    let mut init = crate::jvm::classfile::CodeBuilder::new(2);
    init.aload(0);
    init.invokespecial(writer.methodref("java/lang/Object", "<init>", "()V"), 1, 0);
    init.ret_void();
    writer.add_method(ACC_PRIVATE, "<init>", "()V", &init);
    for (flags, name, descriptor) in [
        (
            ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
            "basic",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        ),
        (
            ACC_PUBLIC | ACC_STATIC | ACC_SYNTHETIC,
            "basic$default",
            "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;",
        ),
        (
            ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
            "overloaded",
            "(Ljava/lang/String;Z)Ljava/lang/String;",
        ),
        (
            ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
            "overloaded",
            "(Ljava/lang/String;)Ljava/lang/String;",
        ),
        (
            ACC_PUBLIC | ACC_STATIC | ACC_SYNTHETIC,
            "overloaded$default",
            "(Ljava/lang/String;ZILjava/lang/Object;)Ljava/lang/String;",
        ),
    ] {
        let mut body = crate::jvm::classfile::CodeBuilder::new(4);
        body.aconst_null();
        body.areturn();
        writer.add_method(flags, name, descriptor, &body);
    }
    writer.set_kotlin_metadata(
        1,
        crate::jvm::classfile::MetadataStamp {
            version: [2, 2, 0],
            pre_release: false,
        },
        48,
        &crate::metadata::encoding::bytes_to_strings(&d1),
        &d2,
    );
    let class_file = directory.join("fixture/Obj.class");
    std::fs::create_dir_all(class_file.parent().expect("package")).expect("package directory");
    std::fs::write(&class_file, writer.finish()).expect("object class");

    let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![
        directory.clone(),
    ])));
    let obj_ty = Ty::obj_name(owner);
    let basic_members = libraries.member_functions(obj_ty, "basic");
    let overloaded_members = libraries.member_functions(obj_ty, "overloaded");
    std::fs::remove_dir_all(&directory).expect("remove fixture");

    assert_eq!(basic_members.overloads.len(), 1);
    let basic_callable = &basic_members.overloads[0].callable;
    assert_eq!(
        basic_callable.member_realization,
        crate::libraries::MemberRealization::Direct {
            pass_receiver: false
        }
    );
    assert_eq!(
        basic_callable
            .default_realization
            .as_deref()
            .map(|default| (
                default.owner,
                default.name.as_str(),
                default.descriptor.as_str()
            )),
        Some((
            owner,
            "basic$default",
            "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;",
        ))
    );

    assert_eq!(overloaded_members.overloads.len(), 1);
    let overloaded_callable = &overloaded_members.overloads[0].callable;
    assert_eq!(
        overloaded_callable.member_realization,
        crate::libraries::MemberRealization::Direct {
            pass_receiver: false
        }
    );
    assert_eq!(
        overloaded_callable
            .default_realization
            .as_deref()
            .map(|default| (
                default.owner,
                default.name.as_str(),
                default.descriptor.as_str()
            )),
        Some((
            owner,
            "overloaded$default",
            "(Ljava/lang/String;ZILjava/lang/Object;)Ljava/lang/String;",
        ))
    );
}

#[test]
fn jvm_generic_var_extension_property_publishes_bounds_and_setter_signature() {
    use crate::metadata::class_builder::{
        ClassTail, JvmClassSignatures, JvmPropertySignature, PropMeta,
    };
    use crate::types::Visibility;

    let directory = std::env::temp_dir().join(format!(
        "krusty-generic-var-prop-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let owner = type_name("fixture/GenericSlotHost");
    let implicit_any = Ty::nullable(Ty::obj("kotlin/Any"));
    let class_e = Ty::ty_param("E", implicit_any);
    let prop_t = Ty::ty_param("T", class_e);
    let prop_u = Ty::ty_param("U", prop_t);
    let class_tparams = [crate::ir::IrTypeParameter {
        name: "E".into(),
        semantic_name: "E".into(),
        bounds: Vec::new(),
        erased_upper_bound: Some(implicit_any),
        variance: crate::types::TypeVariance::Invariant,
        reified: false,
        captured_from_enclosing: false,
    }];
    let property = PropMeta {
        name: "slot".into(),
        ty: prop_u,
        context_params: Vec::new(),
        spellings: Default::default(),
        is_var: true,
        visibility: Visibility::Public,
        has_constant: false,
        is_const: false,
        modifiers: crate::ir::IrPropertyModifiers {
            declared_getter: true,
            declared_setter: true,
            ..Default::default()
        },
        setter_visibility: Visibility::Public,
        return_value_status: Default::default(),
        tparam: None,
        receiver: Some(prop_u),
        type_params: vec![
            crate::ir::IrTypeParameter {
                name: "T".into(),
                semantic_name: "T".into(),
                bounds: vec![(class_e, true)],
                erased_upper_bound: Some(Ty::obj("kotlin/Any")),
                variance: crate::types::TypeVariance::Invariant,
                reified: false,
                captured_from_enclosing: false,
            },
            crate::ir::IrTypeParameter {
                name: "U".into(),
                semantic_name: "U".into(),
                bounds: vec![(prop_t, true)],
                erased_upper_bound: Some(Ty::obj("kotlin/Any")),
                variance: crate::types::TypeVariance::Invariant,
                reified: false,
                captured_from_enclosing: false,
            },
        ],
        setter_parameter_name: None,
        annotations: Default::default(),
        field_annotations: Default::default(),
        accessor_annotations: Default::default(),
        companion: false,
    };
    let (d1, d2) = crate::metadata::class_builder::build_class(
        &crate::metadata::class_id::ResolvedClassId::declared(
            owner,
            type_name("fixture"),
            &["GenericSlotHost"],
        ),
        &[],
        &[property],
        &[],
        &[],
        &ClassTail {
            type_params: &["E".to_string()],
            type_param_bounds: &class_tparams,
            ..Default::default()
        },
        &JvmClassSignatures {
            properties: vec![JvmPropertySignature {
                getter: Some((
                    "getSlot".into(),
                    "(Ljava/lang/Object;)Ljava/lang/Object;".into(),
                )),
                setter: Some((
                    "setSlot".into(),
                    "(Ljava/lang/Object;Ljava/lang/Object;)V".into(),
                )),
                ..Default::default()
            }],
            ..Default::default()
        },
    )
    .expect("generic property metadata");

    let mut writer =
        crate::jvm::classfile::ClassWriter::new("fixture/GenericSlotHost", "java/lang/Object");
    let mut getter_body = crate::jvm::classfile::CodeBuilder::new(2);
    getter_body.aload(1);
    getter_body.areturn();
    writer.add_method(
        crate::jvm::classfile::ACC_PUBLIC,
        "getSlot",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        &getter_body,
    );
    let mut setter_body = crate::jvm::classfile::CodeBuilder::new(3);
    setter_body.ret_void();
    writer.add_method(
        crate::jvm::classfile::ACC_PUBLIC,
        "setSlot",
        "(Ljava/lang/Object;Ljava/lang/Object;)V",
        &setter_body,
    );
    writer.set_kotlin_metadata(
        1,
        crate::jvm::classfile::MetadataStamp {
            version: [2, 2, 0],
            pre_release: false,
        },
        48,
        &crate::metadata::encoding::bytes_to_strings(&d1),
        &d2,
    );
    let class_file = directory.join("fixture/GenericSlotHost.class");
    std::fs::create_dir_all(class_file.parent().expect("package")).expect("package directory");
    std::fs::write(&class_file, writer.finish()).expect("generic property class");

    let libraries = initialized_libraries(std::sync::Arc::new(super::Classpath::new(vec![
        directory.clone(),
    ])));
    let declared = crate::symbol_resolver::declared_member_declarations(
        &libraries,
        Ty::obj_args_name(owner, &[class_e]),
        "slot",
    );
    let applied = crate::symbol_resolver::declared_member_declarations(
        &libraries,
        Ty::obj_args_name(owner, &[Ty::String]),
        "slot",
    );
    std::fs::remove_dir_all(&directory).expect("remove fixture");

    let [declared_prop] = declared.properties() else {
        panic!("expected one declared property");
    };
    let [t_name, u_name] = declared_prop.formals.as_slice() else {
        panic!("expected two formals on slot: {:?}", declared_prop.formals);
    };
    assert_eq!(declared_prop.formal_bounds.len(), 2);
    let getter_sig = declared_prop
        .getter
        .generic_sig
        .as_deref()
        .expect("getter publishes generic signature");
    let setter_sig = declared_prop
        .setter
        .as_deref()
        .and_then(|setter| setter.generic_sig.as_deref())
        .expect("setter publishes generic signature");
    assert_eq!(setter_sig.formals, declared_prop.formals);
    assert_eq!(setter_sig.formal_bounds, declared_prop.formal_bounds);
    assert_eq!(setter_sig.receiver, declared_prop.receiver);
    assert_eq!(setter_sig.params, vec![declared_prop.ty]);
    assert_eq!(setter_sig.ret, Ty::Unit);
    assert_eq!(getter_sig.formal_bounds, declared_prop.formal_bounds);

    let [applied_prop] = applied.properties() else {
        panic!("expected one applied property");
    };
    let refreshed_t = Ty::ty_param(t_name, Ty::String);
    let refreshed_u = Ty::ty_param(u_name, refreshed_t);
    assert_eq!(
        applied_prop.formal_bounds,
        vec![vec![Ty::String], vec![refreshed_t]]
    );
    assert_eq!(applied_prop.receiver, Some(refreshed_u));
    assert_eq!(applied_prop.ty, refreshed_u);

    let applied_getter_sig = applied_prop
        .getter
        .generic_sig
        .as_deref()
        .expect("applied getter keeps generic signature");
    let applied_setter_sig = applied_prop
        .setter
        .as_deref()
        .and_then(|setter| setter.generic_sig.as_deref())
        .expect("applied setter keeps generic signature");
    assert_eq!(applied_getter_sig.formal_bounds, applied_prop.formal_bounds);
    assert_eq!(applied_getter_sig.receiver, Some(refreshed_u));
    assert_eq!(applied_getter_sig.ret, refreshed_u);
    assert_eq!(applied_setter_sig.formal_bounds, applied_prop.formal_bounds);
    assert_eq!(applied_setter_sig.receiver, Some(refreshed_u));
    assert_eq!(applied_setter_sig.params, vec![refreshed_u]);
    assert_eq!(applied_setter_sig.ret, Ty::Unit);
}
