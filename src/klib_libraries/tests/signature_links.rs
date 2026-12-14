use crate::klib::KlibArchive;
use crate::klib_libraries::{
    KlibCalleeOrigin, KlibLibraries, KlibLibraryInput, KlibSignatureLink, KlibStdlibSemantics,
};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::id_signature::KlibAccessorIdSignature;

#[test]
fn whole_program_links_unique_accessor_signatures_without_manifest_edges() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_whole_program_link");
    let inputs = [
        KlibLibraryInput::platform_stdlib(fixtures.join("caller.klib"), KlibStdlibSemantics::Wasm),
        KlibLibraryInput::dependency(fixtures.join("owner.klib")),
    ];
    let caller = KlibArchive::open(inputs[0].path()).unwrap();
    assert!(caller.manifest().unwrap().depends().is_empty());

    for (policy, links_accessors) in [
        (KlibSignatureLink::DeclaringModule, false),
        (KlibSignatureLink::LastLibrary, false),
        (KlibSignatureLink::FirstLibraryExceptInline, false),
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
