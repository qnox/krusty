//! Opening the same KLIB inputs again shares one build of their declarations and bodies, once the
//! set has been opened before.

use std::sync::Arc;

use super::super::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use super::analysis::native_stdlib;

#[test]
fn the_same_inputs_share_one_build_and_another_role_builds_its_own() {
    // The set may have been opened by another test in this process already; after two opens of
    // our own it is kept either way.
    if native_stdlib().is_none() {
        return;
    }
    let first = native_stdlib().expect("the Native stdlib opens again");
    let second = native_stdlib().expect("the Native stdlib opens a third time");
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
