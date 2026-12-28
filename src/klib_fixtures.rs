//! Library fixtures the unit tests read, built from the sources under `tests/fixtures` by the
//! pinned Kotlin release that made them, so no archive is committed. Each is compiled once per
//! distinct input and kept in the fixture cache (`KRUSTY_DEPS_CACHE`, which CI saves).

use krusty_test_support::fixture_klib::cached_native_library_file;
use std::path::PathBuf;

fn native(release: &str, name: &str, arguments: &[&str], sources: &[(&str, &str)]) -> PathBuf {
    cached_native_library_file(release, name, arguments, sources).unwrap_or_else(|error| {
        panic!("build the {name} fixture with Kotlin/Native {release}: {error}")
    })
}

/// `tests/fixtures/klib_signatures`: kotlinc-native 2.4.20's library for the two Kotlin files
/// beside it, split into a `common` and a `native` fragment.
pub(crate) fn signatures() -> PathBuf {
    native(
        "2.4.20",
        "signatures",
        &[
            "-Xmulti-platform",
            "-Xexpect-actual-classes",
            "-XXLanguage:+CompanionBlocksAndExtensions",
            "-Xfragments=common,native",
            "-Xfragment-sources=common:Signatures.kt,native:NativeSignatures.kt",
            "-Xfragment-refines=native:common",
        ],
        &[
            (
                "Signatures.kt",
                include_str!("../tests/fixtures/klib_signatures/Signatures.kt"),
            ),
            (
                "NativeSignatures.kt",
                include_str!("../tests/fixtures/klib_signatures/NativeSignatures.kt"),
            ),
        ],
    )
}

/// `tests/fixtures/klib_private_member`: kotlinc-native 2.2.21's library for `Holder.kt`, the
/// release that serializes a class's private inline member under a public identity.
pub(crate) fn private_member() -> PathBuf {
    native(
        "2.2.21",
        "holder",
        &[],
        &[(
            "Holder.kt",
            include_str!("../tests/fixtures/klib_private_member/Holder.kt"),
        )],
    )
}

/// `tests/fixtures/klib_internal_member`: kotlinc-native 2.4.21's library for `Holder.kt`.
pub(crate) fn internal_member() -> PathBuf {
    native(
        "2.4.21",
        "holder",
        &[],
        &[(
            "Holder.kt",
            include_str!("../tests/fixtures/klib_internal_member/Holder.kt"),
        )],
    )
}

/// `tests/fixtures/klib_dynamic`: Kotlin/JS 2.4.21's library for `Signatures.kt`.
pub(crate) fn dynamic() -> PathBuf {
    js(
        "2.4.21",
        "signatures",
        &[(
            "Signatures.kt",
            include_str!("../tests/fixtures/klib_dynamic/Signatures.kt"),
        )],
    )
}

/// `tests/fixtures/klib_function_type_annotations`: Kotlin/JS 2.4.20's library for
/// `Annotations.kt`.
pub(crate) fn function_type_annotations() -> PathBuf {
    js(
        "2.4.20",
        "annotations",
        &[(
            "Annotations.kt",
            include_str!("../tests/fixtures/klib_function_type_annotations/Annotations.kt"),
        )],
    )
}

fn js(release: &str, name: &str, sources: &[(&str, &str)]) -> PathBuf {
    krusty_test_support::fixture_klib::cached_js_library_file(release, name, sources)
        .unwrap_or_else(|error| {
            panic!("build the {name} fixture with Kotlin/JS {release}: {error}")
        })
}
