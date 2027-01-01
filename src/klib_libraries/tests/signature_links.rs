use crate::klib::KlibArchive;
use crate::klib_libraries::{
    KlibCalleeOrigin, KlibLibraries, KlibLibraryInput, KlibSignatureLink, KlibStdlibSemantics,
};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::id_signature::KlibAccessorIdSignature;

/// The archives of the whole-program fixture `libraries`, built from their sources by the Kotlin/Wasm
/// compiler that wrote them and kept in the fixture cache.
fn whole_program_archives(
    libraries: &[krusty_test_support::fixture_klib::ProgramLibrary<'_>],
) -> std::path::PathBuf {
    use krusty_test_support::fixture_klib::{cached_wasm_js_program, whole_program_release};
    let producing_release = whole_program_release();
    let release =
        crate::kotlin_version::KotlinVersion::parse(&producing_release).expect("a Kotlin release");
    let stdlib = crate::toolchain::kotlin_stdlib_klib_for_release(
        crate::compilation_target::CompilationTarget::WasmJs,
        release,
    )
    .expect("the Kotlin/Wasm JS standard library of the producing release");
    cached_wasm_js_program(&producing_release, &stdlib, libraries)
        .expect("build the whole-program fixture archives")
}

#[test]
fn whole_program_links_unique_accessor_signatures_without_manifest_edges() {
    let fixtures =
        whole_program_archives(&krusty_test_support::fixture_klib::whole_program_link_libraries());
    let inputs = [
        KlibLibraryInput::platform_stdlib(fixtures.join("caller.klib"), KlibStdlibSemantics::Wasm),
        KlibLibraryInput::dependency(fixtures.join("owner.klib")),
    ];
    let caller = KlibArchive::open(inputs[0].path()).unwrap();
    assert!(caller.manifest().unwrap().depends().is_empty());

    for (policy, links_accessors) in [
        (KlibSignatureLink::DeclaringModule, false),
        (KlibSignatureLink::LastLibrary, true),
        (KlibSignatureLink::FirstLibraryExceptInline, true),
        (KlibSignatureLink::FirstLibrary, true),
        (KlibSignatureLink::FirstLibraryAfterInlineExpansion, true),
    ] {
        let libraries = KlibLibraries::open_linked(&inputs, policy).unwrap();
        let without_owner = KlibLibraries::open_linked(&inputs[..1], policy).unwrap();
        let reversed = [inputs[1].clone(), inputs[0].clone()];
        let reversed = KlibLibraries::open_linked(&reversed, policy).unwrap();
        let snapshot = libraries.dependency_body_snapshot().unwrap();
        assert_eq!(
            snapshot != without_owner.dependency_body_snapshot().unwrap(),
            links_accessors,
        );
        assert_eq!(
            snapshot != reversed.dependency_body_snapshot().unwrap(),
            links_accessors,
        );
        let bodies = libraries.declaration_bodies();
        let accessors = bodies
            .callable_references()
            .into_iter()
            .filter_map(|(module, signature)| match signature {
                KlibDeclarationSignature::Accessor(accessor) if module == "caller" => {
                    Some(accessor)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(accessors.len(), 2);
        for accessor in accessors {
            assert!(accessor.property().matches_exact(
                &["owner"],
                &["Counter", "count"],
                0x5d3d8ae5a4c7e606,
                0,
            ));
            assert_eq!(accessor.mask(), 0);
            assert!(matches!(
                (accessor.name(), accessor.member_id()),
                ("<get-count>", 0x98f6883d26cefa05) | ("<set-count>", 0x097229db650c9fd9)
            ));
            let wrong_id = KlibDeclarationSignature::Accessor(KlibAccessorIdSignature::new(
                accessor.property().clone(),
                accessor.name().to_owned(),
                accessor.member_id() ^ 1,
                accessor.mask(),
            ));
            let expected = KlibDependencyCallable {
                module: "exact_owner".to_owned(),
                declaration: KlibDeclarationSignature::Accessor(accessor),
            };
            let bound = KlibDependencyCallable {
                module: "caller".to_owned(),
                declaration: expected.declaration.clone(),
            };
            assert_eq!(bodies.linked(bound.clone()), bound);
            match bodies.linked_origin("caller", &expected.declaration) {
                KlibCalleeOrigin::Exact(target) if links_accessors => {
                    assert_eq!(target, expected);
                    assert_eq!(bodies.function_has_body(&target), Some(false));
                }
                KlibCalleeOrigin::Missing if !links_accessors => {}
                _ => panic!(
                    "unexpected origin for {:?} under {policy:?}",
                    expected.declaration
                ),
            }
            assert!(matches!(
                bodies.linked_origin("caller", &wrong_id),
                KlibCalleeOrigin::Missing
            ));
        }
    }
}

#[test]
fn a_serialized_fake_override_uses_the_linked_class_and_its_declared_supertype() {
    use crate::klib_libraries::declaration_bodies::LocatedClass;
    use crate::metadata::id_signature::KlibPublicIdSignature;
    use crate::types::type_name;

    let fixture = whole_program_archives(
        &krusty_test_support::fixture_klib::whole_program_inheritance_libraries(),
    );
    let caller = KlibLibraryInput::dependency(fixture.join("caller.klib"));
    let related_caller = KlibLibraryInput::dependency(fixture.join("caller_with_manifest.klib"));
    let owner = KlibLibraryInput::dependency(fixture.join("owner.klib"));
    let alternate = KlibLibraryInput::dependency(fixture.join("alternate.klib"));

    let module = "inherited_caller";
    let class = KlibPublicIdSignature::classifier(type_name("owner/ChildCounter"));
    let fixture_library = KlibLibraries::open(std::slice::from_ref(&caller)).unwrap();
    let bodies = fixture_library.declaration_bodies();
    let (found_module, inherited) = bodies
        .callable_references()
        .into_iter()
        .find(|(module, signature)| {
            matches!(signature, KlibDeclarationSignature::Public(signature)
            if module == "inherited_caller" && signature.matches_exact(
                &["owner"], &["ChildCounter", "count"], 0x26856c5133d485b6, 0,
            ))
        })
        .expect("the initializer lambda names the exact inherited member");
    assert_eq!(found_module, module);

    let owner_class = ("inherited_owner", "Counter");
    let alternate_class = ("inherited_alternate", "AlternateCounter");
    // The class each policy links `ChildCounter` to when two libraries serialize it: the first
    // library of the input order, the last of kotlinc's library order, or the first of that order.
    // `related_caller` lists the owner as a dependency, which kotlinc's order places before it.
    let cases = [
        (KlibSignatureLink::DeclaringModule, None),
        (
            KlibSignatureLink::LastLibrary,
            Some([alternate_class, owner_class, alternate_class]),
        ),
        (
            KlibSignatureLink::FirstLibraryExceptInline,
            Some([owner_class, alternate_class, owner_class]),
        ),
        (
            KlibSignatureLink::FirstLibrary,
            Some([owner_class, alternate_class, alternate_class]),
        ),
        (
            KlibSignatureLink::FirstLibraryAfterInlineExpansion,
            Some([owner_class, alternate_class, alternate_class]),
        ),
    ];
    for (policy, winners) in cases {
        let whole_program = winners.is_some();
        for (inputs, declared_owner, expected) in [
            (vec![caller.clone()], false, None),
            (
                vec![caller.clone(), owner.clone()],
                false,
                whole_program.then_some(owner_class),
            ),
            (
                vec![caller.clone(), owner.clone(), alternate.clone()],
                false,
                winners.map(|winners| winners[0]),
            ),
            (
                vec![caller.clone(), alternate.clone(), owner.clone()],
                false,
                winners.map(|winners| winners[1]),
            ),
            (
                vec![related_caller.clone(), alternate.clone(), owner.clone()],
                true,
                Some(winners.map_or(owner_class, |winners| winners[2])),
            ),
        ] {
            let libraries = KlibLibraries::open_linked(&inputs, policy).unwrap();
            let bodies = libraries.declaration_bodies();
            let found_class = bodies.public_class(module, &class);
            assert!(match found_class {
                LocatedClass::One(_) => declared_owner,
                LocatedClass::Missing => !declared_owner,
                LocatedClass::Several => false,
            });
            match (bodies.linked_origin(module, &inherited), expected) {
                (KlibCalleeOrigin::Exact(target), Some((owner, classifier))) => {
                    assert_eq!(target.module, owner);
                    let KlibDeclarationSignature::Public(target) = target.declaration else {
                        panic!("the inherited member is a function");
                    };
                    assert!(target.matches_exact(
                        &["owner"],
                        &[classifier, "count"],
                        0x26856c5133d485b6,
                        0,
                    ));
                }
                (KlibCalleeOrigin::Missing, None) => {}
                _ => panic!("unexpected inherited origin under {policy:?} with {expected:?}"),
            }
            let wrong_id = KlibDeclarationSignature::Public(
                class.member_function("count", "count(kotlin.String){}"),
            );
            assert!(matches!(
                bodies.linked_origin(module, &wrong_id),
                KlibCalleeOrigin::Missing
            ));
        }
    }
}
