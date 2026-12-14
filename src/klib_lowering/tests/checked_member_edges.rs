//! Edges the emission closure requires from a class initialization, not only from the constructor
//! body's own symbols.

use super::*;

#[test]
fn an_ordinary_class_freezes_its_inherited_interface_default_on_dispatch() {
    use crate::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};

    let target = crate::compilation_target::CompilationTarget::WasmJs;
    let Some(stdlib) = crate::toolchain::kotlin_stdlib_klib(target) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Wasm JS stdlib required"
        );
        return;
    };
    // Kotlin/Wasm 2.4.21, with the fixture directory as -Xklib-relative-path-base.
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_inherited_class_defaults/inheritance.klib");
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(stdlib, KlibStdlibSemantics::Wasm),
        KlibLibraryInput::dependency(fixture),
    ])
    .expect("open the Kotlin/Wasm fixture");
    let default = libraries
        .classifier(type_name("fixture/inheriteddefaults/Defaults"))
        .unwrap();
    let default = libraries
        .external_callable(
            default.declared_callables["value"].functions()[0]
                .callable
                .external_identity
                .unwrap(),
        )
        .unwrap();
    let default = default.klib_body_callable().unwrap().identity();

    let reaches_default = |compilation: &KlibLibraries, root: &str| {
        let symbols = compilation.symbols(
            SymbolNamespace::Package(type_name("fixture/inheriteddefaults")),
            root,
        );
        let [function] = symbols.callables.functions() else {
            panic!("the fixture declares one {root} function");
        };
        let realization = compilation
            .external_callable(function.callable.external_identity.unwrap())
            .unwrap();
        crate::resolve::for_checked_klib_bodies(
            compilation,
            compilation.declaration_bodies(),
            [realization.klib_body_callable().unwrap()],
            &[],
        )
        .unwrap()
        .member_edges()
        .contains_key(default)
    };
    // Both roots are necessary, and either may be checked first in the same compilation.
    for (first, second) in [("read", "construct"), ("construct", "read")] {
        let compilation = libraries.for_compilation();
        assert!(!reaches_default(&compilation, first), "{first} alone");
        assert!(
            reaches_default(&compilation, second),
            "{first} then {second}"
        );
    }
    assert!(reaches_default(&libraries.for_compilation(), "useDefault"));
}

/// `IntRange`'s initialization emits the members dispatch reaches. One of those bodies calls
/// `kotlin.Any.toString`. The checked graph has to freeze that edge before emission asks for it.
#[test]
fn int_range_initialization_freezes_any_tostring() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let any = libraries.classifier(type_name("kotlin/Any")).expect("Any");
    let any_to_string = libraries
        .external_callable(
            any.declared_callables["toString"].functions()[0]
                .callable
                .external_identity
                .unwrap(),
        )
        .expect("Any.toString realization");
    let any_to_string = any_to_string
        .klib_body_callable()
        .expect("Any.toString body")
        .identity()
        .clone();
    let range = libraries
        .classifier(type_name("kotlin/ranges/IntRange"))
        .expect("IntRange");
    let constructor = range
        .constructors
        .iter()
        .find(|constructor| constructor.params.is_empty())
        .or_else(|| range.constructors.first())
        .expect("IntRange constructor");
    let constructor = libraries
        .external_callable(constructor.external_identity.expect("constructor identity"))
        .expect("IntRange constructor realization");
    let selected = constructor
        .klib_body_callable()
        .expect("IntRange constructor body");
    let facts = crate::resolve::for_checked_klib_bodies(
        &libraries,
        libraries.declaration_bodies(),
        [selected],
        &[],
    )
    .expect("IntRange initialization has checked member edges");
    let edge = facts
        .member_edges()
        .get(&any_to_string)
        .expect("kotlin.Any.toString is reached from IntRange's initialization");
    assert_eq!(
        edge.semantic_role,
        Some(crate::types::SemanticCallRole::KotlinAnyToString)
    );
}

/// `throwOnFailure` reads `Result.Failure.exception`. Emission lowers that accessor with the class
/// `Failure`'s primary constructor materializes, and closes that initialization with it, so the
/// checked graph reaches the constructor and the `kotlin.Any.hashCode` that `Failure.hashCode`
/// calls.
#[test]
fn a_reached_member_freezes_its_class_initialization() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let any = libraries.classifier(type_name("kotlin/Any")).expect("Any");
    let any_hash_code = libraries
        .external_callable(
            any.declared_callables["hashCode"].functions()[0]
                .callable
                .external_identity
                .unwrap(),
        )
        .expect("Any.hashCode realization")
        .klib_body_callable()
        .expect("Any.hashCode body")
        .identity()
        .clone();
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("kotlin")),
        "throwOnFailure",
    );
    let [throw_on_failure] = symbols.callables.functions() else {
        panic!("the stdlib's one throwOnFailure");
    };
    let throw_on_failure = libraries
        .external_callable(throw_on_failure.callable.external_identity.unwrap())
        .expect("throwOnFailure realization");
    let failure = libraries
        .classifier(type_name("kotlin/Result.Failure"))
        .expect("Result.Failure");
    let [constructor] = failure.constructors.as_slice() else {
        panic!("Failure's one primary constructor");
    };
    let constructor = libraries
        .external_callable(constructor.external_identity.expect("constructor identity"))
        .expect("Failure constructor realization")
        .klib_body_callable()
        .expect("Failure constructor body")
        .identity()
        .clone();
    let facts = crate::resolve::for_checked_klib_bodies(
        &libraries,
        libraries.declaration_bodies(),
        [throw_on_failure
            .klib_body_callable()
            .expect("throwOnFailure body")],
        &[],
    )
    .expect("throwOnFailure has checked member edges");
    assert!(facts.reached_constructors().contains(&constructor));
    let edge = facts
        .member_edges()
        .get(&any_hash_code)
        .expect("kotlin.Any.hashCode is reached from Failure's initialization");
    assert_eq!(
        edge.semantic_role,
        Some(crate::types::SemanticCallRole::KotlinAnyHashCode)
    );
}

#[test]
fn a_read_enum_freezes_its_inherited_dispatch_member() {
    let target = crate::compilation_target::CompilationTarget::WasmWasi;
    let Some(stdlib) = crate::toolchain::kotlin_stdlib_klib(target) else {
        return;
    };
    let libraries =
        KlibLibraries::open(&[crate::klib_libraries::KlibLibraryInput::platform_stdlib(
            stdlib,
            crate::klib_libraries::KlibStdlibSemantics::Wasm,
        )])
        .expect("open the Wasm WASI stdlib");
    let enum_class = libraries
        .classifier(type_name("kotlin/Enum"))
        .expect("Enum");
    let compare = enum_class.declared_callables["compareTo"].functions()[0]
        .callable
        .external_identity
        .expect("the enum comparison's provider identity");
    let realization = libraries
        .external_callable(compare)
        .expect("the provider declaration");
    let compare = realization
        .klib_body_callable()
        .expect("the comparison body")
        .identity();
    let facts = crate::resolve::for_checked_klib_bodies_reading(
        &libraries,
        libraries.declaration_bodies(),
        [],
        &[],
        &[type_name("kotlin/time/DurationUnit")],
    )
    .expect("freeze the enum's initialization and inherited dispatch");
    assert!(facts.member_edges().contains_key(compare));
}

/// A compilation's consumers extend one checked graph: walking two root sets one after the other
/// freezes what walking both together does, and the later walk keeps what the earlier froze.
#[test]
fn successive_walks_extend_one_graph() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let selected = |class: &str| {
        let class = libraries.classifier(type_name(class)).expect("class");
        let constructor = class
            .constructors
            .iter()
            .find(|constructor| constructor.params.is_empty())
            .or_else(|| class.constructors.first())
            .expect("constructor");
        libraries
            .external_callable(constructor.external_identity.expect("constructor identity"))
            .expect("constructor realization")
    };
    let range = selected("kotlin/ranges/IntRange");
    let progression = selected("kotlin/ranges/LongRange");
    let range = range.klib_body_callable().expect("IntRange body");
    let progression = progression.klib_body_callable().expect("LongRange body");

    let together = libraries.for_compilation();
    let both = crate::resolve::for_checked_klib_bodies(
        &together,
        together.declaration_bodies(),
        [range, progression],
        &[],
    )
    .expect("both roots are checked");

    let shared = libraries.for_compilation();
    let first =
        crate::resolve::for_checked_klib_bodies(&shared, shared.declaration_bodies(), [range], &[])
            .expect("the first root is checked");
    let second = crate::resolve::for_checked_klib_bodies(
        &shared,
        shared.declaration_bodies(),
        [progression],
        &[],
    )
    .expect("the second root is checked");

    let keys = |facts: &crate::ir::CheckedKlibDependencyFacts| {
        let mut keys = facts.member_edges().keys().cloned().collect::<Vec<_>>();
        keys.sort_by_key(|key| format!("{key:?}"));
        keys
    };
    assert!(keys(&first)
        .iter()
        .all(|key| second.member_edges().contains_key(key)));
    assert_eq!(keys(&second), keys(&both));
    assert_eq!(
        second.builtin_implementations().len(),
        both.builtin_implementations().len()
    );
}

/// A class whose initialization the walk reads inherits the interface defaults it does not
/// override, and a walked body calling the declaration one implements runs it. The checked graph
/// holds those defaults as emission does, so `CoroutineContext.plus` calling `fold` freezes the
/// `Element.fold` body an `AbstractCoroutineContextElement` inherits.
#[test]
fn a_constructed_class_releases_the_interface_default_a_walked_call_implements() {
    let target = crate::compilation_target::CompilationTarget::WasmWasi;
    let Some(stdlib) = crate::toolchain::kotlin_stdlib_klib(target) else {
        return;
    };
    let libraries =
        KlibLibraries::open(&[crate::klib_libraries::KlibLibraryInput::platform_stdlib(
            stdlib,
            crate::klib_libraries::KlibStdlibSemantics::Wasm,
        )])
        .expect("open the Wasm WASI stdlib");
    let member = |class: &str, name: &str| {
        let class = libraries.classifier(type_name(class)).expect("class");
        libraries
            .external_callable(
                class.declared_callables[name].functions()[0]
                    .callable
                    .external_identity
                    .expect("provider identity"),
            )
            .expect("realization")
    };
    let element = libraries
        .classifier(type_name(
            "kotlin/coroutines/AbstractCoroutineContextElement",
        ))
        .expect("AbstractCoroutineContextElement");
    let constructor = libraries
        .external_callable(
            element.constructors[0]
                .external_identity
                .expect("constructor identity"),
        )
        .expect("constructor realization");
    let plus = member("kotlin/coroutines/CoroutineContext", "plus");
    let fold = member("kotlin/coroutines/CoroutineContext.Element", "fold");
    let fold = fold
        .klib_body_callable()
        .expect("Element.fold body")
        .identity();
    let facts = crate::resolve::for_checked_klib_bodies(
        &libraries,
        libraries.declaration_bodies(),
        [
            constructor.klib_body_callable().expect("constructor body"),
            plus.klib_body_callable().expect("plus body"),
        ],
        &[],
    )
    .expect("the constructor and plus are checked");
    assert!(facts.member_edges().contains_key(fold));
}
