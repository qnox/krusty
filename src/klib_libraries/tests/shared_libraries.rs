//! Opening the same KLIB inputs twice shares one build of their declarations and bodies.

use std::sync::Arc;

use super::super::fixtures::native_stdlib;
use super::super::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

#[test]
fn the_same_inputs_share_one_build_and_another_role_builds_its_own() {
    let Some(first) = native_stdlib() else {
        return;
    };
    let second = native_stdlib().expect("the Native stdlib opens again");
    assert!(Arc::ptr_eq(&first.inventory, &second.inventory));
    assert!(Arc::ptr_eq(&first.bodies, &second.bodies));
    assert!(Arc::ptr_eq(&first.inline_bodies, &second.inline_bodies));
    assert!(Arc::ptr_eq(&first.references, &second.references));

    let path =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::Native)
            .unwrap();
    let as_dependency = KlibLibraries::open(&[KlibLibraryInput::dependency(path.clone())])
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(!Arc::ptr_eq(&first.inventory, &as_dependency.inventory));
    let plain = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        path,
        KlibStdlibSemantics::Plain,
    )])
    .unwrap_or_else(|error| panic!("{error}"));
    assert!(!Arc::ptr_eq(&first.inventory, &plain.inventory));
}
