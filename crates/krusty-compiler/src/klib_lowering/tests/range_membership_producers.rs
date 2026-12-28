//! Official serialized range-literal memberships: ordinary `rangeTo` and `contains` calls.

use super::*;
use crate::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};

const LIBRARY: &str =
    include_str!("../../../../../tests/fixtures/klib_range_membership/Library.kt");

/// `value in 0L..10L` over an `Int` value calls the stdlib's `LongRange.contains(Int)`
/// extension. The body is its ordinary calls, frozen by the checked dependency graph like any
/// other, so the body declines only where this unit has no class to construct the range with.
#[test]
fn official_mixed_element_membership_lowers_as_its_calls() {
    let Some(root) = distribution_root() else {
        return;
    };
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let work = loop {
        let ordinal = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "krusty-klib-range-membership-{}-{ordinal}",
            std::process::id()
        ));
        match std::fs::create_dir(&directory) {
            Ok(()) => break directory,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("create producer directory: {error}"),
        }
    };
    let source = work.join("Membership.kt");
    std::fs::write(&source, LIBRARY).unwrap();
    let library = work.join("membership");
    let output = std::process::Command::new(root.join("bin/kotlinc-native"))
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .expect("run exact Native KLIB producer");
    assert!(
        output.status.success(),
        "producer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read official serialized membership declarations");
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), "mixed");
    let [function] = symbols.callables.functions() else {
        panic!("one producer declaration")
    };
    let selected = libraries
        .external_callable(function.callable.external_identity.unwrap())
        .unwrap();
    let callable = selected.klib_body_callable().unwrap();
    let checked = crate::compiler::checked_klib_bodies::for_checked_klib_bodies(
        &libraries,
        libraries.declaration_bodies(),
        [callable],
        &[],
    )
    .expect("the membership has checked call edges");
    let members = super::sam_conversions::checked_member_declarations(&libraries, &checked);
    let facts = KlibCalleeFacts::with_reference_declarations(
        [callable],
        members.iter().filter_map(|(target, declaration)| {
            declaration
                .klib_body_callable()
                .map(|callable| (*target, callable))
        }),
    )
    .with_checked_dependency_facts(&checked);
    let mut unit = DependencyBodyUnit::default();
    assert_eq!(
        unit.lower_function_with_intrinsics(
            callable,
            libraries.declaration_bodies(),
            &facts,
            libraries.intrinsic_facts(),
        )
        .map(|_| ())
        .map_err(|decline| decline.to_string()),
        Err(
            "the KLIB body of `fixture.mixed` (it reaches the KLIB body of `kotlin.Long.rangeTo` \
             (it calls `kotlin.ranges.LongRange.<init>`))"
                .to_owned()
        )
    );
    super::demo_package::assert_unit_is_empty(&unit);
    std::fs::remove_dir_all(work).unwrap();
}

/// Range members may materialize their progression's initialization. CharProgression.last calls
/// the selected Int.toChar from a field initializer, not its constructor's serialized body.
#[test]
fn char_range_body_graph_freezes_its_exact_initializer_conversion_edge() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let owner = libraries
        .classifier(type_name("kotlin/Int"))
        .expect("Int declaration");
    let [conversion] = owner.declared_callables["toChar"].functions() else {
        panic!("one zero-argument Int.toChar declaration")
    };
    let conversion = libraries
        .external_callable(conversion.callable.external_identity.unwrap())
        .unwrap();
    let conversion = conversion.klib_body_callable().unwrap();
    let progression = libraries
        .classifier(type_name("kotlin/ranges/CharProgression"))
        .expect("CharProgression declaration");
    let [constructor] = progression.constructors.as_slice() else {
        panic!("one progression constructor");
    };
    let constructor = libraries
        .external_callable(constructor.external_identity.unwrap())
        .unwrap();
    let membership = frozen(&libraries, "kotlin/text", "isSurrogate", Ty::Char, &[]);
    for selected in [
        constructor.klib_body_callable().unwrap(),
        membership.klib_body_callable().unwrap(),
    ] {
        let facts = crate::compiler::checked_klib_bodies::for_checked_klib_bodies(
            &libraries,
            libraries.declaration_bodies(),
            [selected],
            &[],
        )
        .expect("the selected range graph has complete checked declarations");
        assert!(
            facts
                .reached_constructors()
                .contains(constructor.klib_body_callable().unwrap().identity()),
            "the exact progression constructor is not reached from {:?}",
            selected.identity()
        );
        assert!(
            facts.member_edges().contains_key(conversion.identity()),
            "the exact Int.toChar initializer edge is missing from {:?}",
            selected.identity()
        );
    }
}
