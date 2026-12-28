use super::*;
use crate::jvm::jvm_libraries::declared_collection_barrier_role;
use crate::libraries::{CollectionBarrier, CollectionBarrierOutcome};

#[test]
fn mapped_number_members_publish_only_their_kotlin_names() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    let classifier = libraries
        .classifier_record(type_name("kotlin/Number"))
        .expect("Number classifier");
    assert!(classifier.members.iter().any(
        |member| member.name == "toInt" && member.physical_name.as_deref() == Some("intValue")
    ));
    assert!(
        classifier
            .members
            .iter()
            .all(|member| member.name != "intValue"),
        "provider boundary must not leak the physical Java spelling"
    );
}

#[test]
fn an_explicit_java_number_keeps_its_jdk_member_names() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    let classifier = libraries
        .classifier_record(type_name("java/lang/Number"))
        .expect("java.lang.Number classifier");
    assert!(classifier
        .members
        .iter()
        .any(|member| member.name == "intValue" && member.physical_name.is_none()));
    assert!(
        classifier
            .members
            .iter()
            .all(|member| member.name != "toInt"),
        "the Java class does not declare Kotlin's `toInt`"
    );
}

#[test]
fn atomics_map_onto_the_jdk_one_way() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    let kotlin = libraries
        .classifier_record(type_name("kotlin/concurrent/atomics/AtomicInt"))
        .expect("AtomicInt classifier");
    for (source, physical) in [
        ("load", "get"),
        ("store", "set"),
        ("fetchAndAdd", "getAndAdd"),
    ] {
        assert!(
            kotlin.members.iter().any(|member| {
                member.name == source && member.physical_name.as_deref() == Some(physical)
            }),
            "missing {source} realized by {physical}"
        );
    }
    assert!(kotlin.members.iter().all(|member| member.name != "get"));

    let java = libraries
        .classifier_record(type_name("java/util/concurrent/atomic/AtomicInteger"))
        .expect("AtomicInteger classifier");
    assert!(java.members.iter().any(|member| member.name == "get"));
    assert!(
        java.members.iter().all(|member| member.name != "load"),
        "a Java AtomicInteger keeps its Java names"
    );
    assert!(
        !java
            .supertypes
            .contains_name(type_name("kotlin/concurrent/atomics/AtomicInt")),
        "a Java AtomicInteger is not a Kotlin AtomicInt"
    );
    assert!(
        !kotlin.inheritance.is_extensible,
        "a Kotlin AtomicInt is final"
    );
    assert!(
        java.inheritance.is_extensible,
        "a Java AtomicInteger is open"
    );
    assert!(!kotlin.inheritance.has_no_arg_constructor);
    assert!(java.inheritance.has_no_arg_constructor);

    let array = libraries
        .classifier_record(type_name("kotlin/concurrent/atomics/AtomicArray"))
        .expect("AtomicArray classifier");
    assert_eq!(
        array
            .constructors
            .iter()
            .map(|constructor| constructor.descriptor.as_str())
            .collect::<Vec<_>>(),
        ["([Ljava/lang/Object;)V"],
        "an AtomicArray constructs only as its Kotlin declaration states"
    );
}

#[test]
fn mapped_kotlin_number_publishes_jdk_realizations_without_stdlib() {
    let Some(jdk) = crate::toolchain::jdk_modules() else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![jdk]),
    ));
    let classifier = libraries
        .classifier_record(type_name("kotlin/Number"))
        .expect("kotlin.Number");
    for (source, physical) in [
        ("toByte", "byteValue"),
        ("toShort", "shortValue"),
        ("toInt", "intValue"),
        ("toLong", "longValue"),
        ("toFloat", "floatValue"),
        ("toDouble", "doubleValue"),
    ] {
        assert!(
            classifier.members.iter().any(|member| {
                member.name == source && member.physical_name.as_deref() == Some(physical)
            }),
            "missing {source} realized by {physical}"
        );
    }
    assert!(classifier.members.iter().all(|member| {
        !matches!(
            member.name.as_str(),
            "byteValue" | "shortValue" | "intValue" | "longValue" | "floatValue" | "doubleValue"
        )
    }));
}

#[test]
fn mapped_throwable_constructors_keep_kotlin_parameter_names_and_jvm_realizations() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    let classifier = libraries
        .classifier_record(type_name("kotlin/Throwable"))
        .expect("Throwable classifier");
    let constructor = classifier
        .constructors
        .iter()
        .find(|constructor| constructor.call_sig.param_names.as_slice() == ["message", "cause"])
        .expect("Kotlin Throwable(message, cause) declaration");

    assert_eq!(
        constructor.params,
        [
            Ty::nullable(Ty::String),
            Ty::nullable(Ty::obj("kotlin/Throwable"))
        ]
    );
    assert_eq!(
        constructor.physical_params,
        [
            Ty::platform_nullable(Ty::String),
            Ty::platform_nullable(Ty::obj("kotlin/Throwable"))
        ]
    );
    assert_eq!(
        constructor.descriptor,
        "(Ljava/lang/String;Ljava/lang/Throwable;)V"
    );
}

#[test]
fn mapped_mutable_list_publishes_its_applied_read_only_supertype() {
    let Some(stdlib) = crate::toolchain::stdlib_jar() else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib]),
    ));
    let actual = Ty::obj_args("kotlin/collections/MutableList", &[Ty::String]);
    let supertypes = crate::symbol_resolver::direct_supertypes(&libraries, actual);
    assert!(
        supertypes.contains(&Ty::obj_args("kotlin/collections/List", &[Ty::String])),
        "MutableList<String> direct supertypes: {supertypes:?}"
    );
    assert!(crate::symbol_resolver::resolution_subtype(
        &libraries,
        actual,
        Ty::obj_args("kotlin/collections/List", &[Ty::String]),
    ));
}

#[test]
fn decoded_collection_barrier_role_is_declaration_exact() {
    let Some(stdlib) = crate::toolchain::stdlib_jar() else {
        return;
    };
    let classpath = crate::jvm::classpath::Classpath::new(vec![stdlib]);
    assert_eq!(
        declared_collection_barrier_role(
            &classpath,
            type_name("kotlin/collections/MutableCollection"),
            "remove",
            "(Ljava/lang/Object;)Z",
        ),
        Some(CollectionBarrier {
            checked_parameters: &[0],
            outcome: CollectionBarrierOutcome::False,
            inherited: false,
        })
    );
    assert_eq!(
        declared_collection_barrier_role(
            &classpath,
            type_name("kotlin/collections/MutableMap"),
            "remove",
            "(Ljava/lang/Object;Ljava/lang/Object;)Z",
        ),
        Some(CollectionBarrier {
            checked_parameters: &[0, 1],
            outcome: CollectionBarrierOutcome::False,
            inherited: false,
        })
    );
    assert_eq!(
        declared_collection_barrier_role(
            &classpath,
            type_name("kotlin/collections/MutableCollection"),
            "add",
            "(Ljava/lang/Object;)Z",
        ),
        None,
        "a same-signature ordinary collection member must keep its parameter assertion"
    );
    assert_eq!(
        declared_collection_barrier_role(
            &classpath,
            type_name("example/MutableCollection"),
            "remove",
            "(Ljava/lang/Object;)Z",
        ),
        None
    );
}

#[test]
fn atomic_exchange_uses_the_stdlib_jvm8_static_realizations() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    for (owner, name, physical, descriptor) in [
        ("AtomicInt", "compareAndExchange", "AtomicInteger", "II)I"),
        ("AtomicLong", "compareAndExchange", "AtomicLong", "JJ)J"),
        (
            "AtomicBoolean",
            "compareAndExchange",
            "AtomicBoolean",
            "ZZ)Z",
        ),
        (
            "AtomicReference",
            "compareAndExchange",
            "AtomicReference",
            "Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        ),
        (
            "AtomicIntArray",
            "compareAndExchangeAt",
            "AtomicIntegerArray",
            "III)I",
        ),
        (
            "AtomicLongArray",
            "compareAndExchangeAt",
            "AtomicLongArray",
            "IJJ)J",
        ),
        (
            "AtomicArray",
            "compareAndExchangeAt",
            "AtomicReferenceArray",
            "ILjava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        ),
    ] {
        let classifier = libraries
            .classifier_record(type_name(&format!("kotlin/concurrent/atomics/{owner}")))
            .expect("atomic declaration");
        let members = classifier
            .members
            .iter()
            .filter(|m| m.name == name)
            .collect::<Vec<_>>();
        let [member] = members.as_slice() else {
            panic!("one declared {owner}.{name}")
        };
        assert_eq!(
            member.owner,
            Some(type_name("kotlin/concurrent/internal/AtomicIntrinsicsKt"))
        );
        assert_eq!(member.physical_name.as_deref(), Some("compareAndExchange"));
        assert_eq!(
            member.descriptor,
            format!("(Ljava/util/concurrent/atomic/{physical};{descriptor}")
        );
        assert_eq!(
            member.realization,
            crate::libraries::MemberRealization::Direct {
                pass_receiver: true
            }
        );
        assert_eq!(
            member.params.len(),
            if name.ends_with("At") { 3 } else { 2 }
        );
        assert_eq!(
            member
                .generic_sig
                .as_ref()
                .expect("semantic signature")
                .params
                .len(),
            member.params.len()
        );
    }
}

fn applied(owner: &str, args: &[Ty]) -> Ty {
    if args.is_empty() {
        Ty::obj(owner)
    } else {
        Ty::obj_args(owner, args)
    }
}

fn has_property(
    libraries: &super::super::JvmLibraries,
    owner: &str,
    args: &[Ty],
    name: &str,
) -> bool {
    crate::symbol_resolver::SymbolResolver::new(libraries)
        .select_member_property(applied(owner, args), name)
        .is_some()
}

fn declares_function(
    libraries: &super::super::JvmLibraries,
    owner: &str,
    args: &[Ty],
    name: &str,
) -> bool {
    !matches!(
        crate::symbol_resolver::declared_member_callables(libraries, applied(owner, args), name),
        crate::libraries::Callables::None | crate::libraries::Callables::Properties(_)
    )
}

fn call_has_function(
    libraries: &super::super::JvmLibraries,
    owner: &str,
    args: &[Ty],
    name: &str,
) -> bool {
    crate::symbol_resolver::SymbolResolver::new(libraries)
        .receiver_callables(applied(owner, args), name)
        .functions()
        .iter()
        .any(|function| function.kind == crate::libraries::FnKind::Member)
}

/// `java.util.Collection` and `java.util.Map`, named as Java types, keep the methods that realize
/// their own Kotlin properties. Classes that inherit those properties (`List`, `Set`, `HashMap`,
/// `ArrayList`) and the Kotlin faces themselves still expose the properties.
#[test]
fn java_collection_faces_keep_their_own_realizing_methods() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let libraries = initialized_libraries(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
    ));
    let string = Ty::String;
    let pair = [string, string];
    let one = [string];

    assert!(
        !has_property(&libraries, "java/util/Map", &pair, "size"),
        "java.util.Map.size is a method"
    );
    assert!(declares_function(
        &libraries,
        "java/util/Map",
        &pair,
        "size"
    ));
    assert!(!has_property(&libraries, "java/util/Map", &pair, "keys"));
    assert!(!has_property(&libraries, "java/util/Map", &pair, "values"));
    assert!(declares_function(
        &libraries,
        "java/util/Map",
        &pair,
        "values"
    ));
    assert!(!has_property(&libraries, "java/util/Map", &pair, "entries"));
    assert!(declares_function(
        &libraries,
        "java/util/Map",
        &pair,
        "keySet"
    ));
    assert!(declares_function(
        &libraries,
        "java/util/Map",
        &pair,
        "entrySet"
    ));
    assert!(call_has_function(
        &libraries,
        "java/util/Map",
        &pair,
        "size"
    ));
    assert!(call_has_function(
        &libraries,
        "java/util/Map",
        &pair,
        "keySet"
    ));
    assert!(call_has_function(
        &libraries,
        "java/util/Map",
        &pair,
        "entrySet"
    ));
    assert!(!call_has_function(
        &libraries,
        "java/util/Map",
        &pair,
        "keys"
    ));

    assert!(!has_property(
        &libraries,
        "java/util/Collection",
        &one,
        "size"
    ));
    assert!(declares_function(
        &libraries,
        "java/util/Collection",
        &one,
        "size"
    ));

    assert!(has_property(&libraries, "java/util/List", &one, "size"));
    assert!(!declares_function(
        &libraries,
        "java/util/List",
        &one,
        "size"
    ));
    assert!(!call_has_function(
        &libraries,
        "java/util/List",
        &one,
        "size"
    ));
    assert!(!call_has_function(
        &libraries,
        "java/util/HashMap",
        &pair,
        "size"
    ));
    assert!(has_property(&libraries, "java/util/Set", &one, "size"));
    assert!(has_property(
        &libraries,
        "java/util/ArrayList",
        &one,
        "size"
    ));
    assert!(has_property(&libraries, "java/util/HashMap", &pair, "size"));
    assert!(has_property(&libraries, "java/util/HashMap", &pair, "keys"));
    assert!(has_property(
        &libraries,
        "kotlin/collections/Map",
        &pair,
        "size"
    ));
    assert!(has_property(
        &libraries,
        "kotlin/collections/Collection",
        &one,
        "size"
    ));
}
