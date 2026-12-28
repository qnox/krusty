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

/// The Compose runtime's KLIBs for `target`, from Google's Maven repository: the runtime and its
/// annotations at Compose `version` and the collection library they depend on.
fn compose_runtime(
    target: krusty_test_support::fixture_klib::ComposeTarget,
    version: &str,
) -> Vec<PathBuf> {
    use krusty_test_support::fixture_klib::ComposeTarget;
    let suffix = match target {
        ComposeTarget::Js => "js",
        ComposeTarget::WasmJs => "wasm-js",
    };
    let fetch = |group: &str, artifact: &str, version: &str| {
        crate::toolchain::fetch_google_maven_artifact_or_reason(
            group,
            &format!("{artifact}-{suffix}"),
            version,
            "klib",
        )
        .unwrap_or_else(|error| panic!("fetch the Compose {artifact} KLIB: {error}"))
    };
    vec![
        fetch("androidx.compose.runtime", "runtime", version),
        fetch("androidx.compose.runtime", "runtime-annotation", version),
        fetch("androidx.collection", "collection", "1.5.0"),
    ]
}

fn compose(
    release: &str,
    target: krusty_test_support::fixture_klib::ComposeTarget,
    runtime: &str,
    name: &str,
    arguments: &[&str],
    sources: &[(&str, &str)],
) -> PathBuf {
    krusty_test_support::fixture_klib::cached_compose_library_file(
        release,
        target,
        name,
        arguments,
        &compose_runtime(target, runtime),
        sources,
    )
    .unwrap_or_else(|error| panic!("build the {name} fixture with Kotlin {release}: {error}"))
}

const COMPOSABLE: &str = include_str!("../tests/fixtures/klib_compose/Composable.kt");

/// `tests/fixtures/klib_compose/composable.klib`: Kotlin/JS 2.4.21 with its Compose plugin against
/// Compose runtime 1.12.1, from `Composable.kt` compiled as `Lib.kt`.
pub(crate) fn composable() -> PathBuf {
    use krusty_test_support::fixture_klib::ComposeTarget;
    compose(
        "2.4.21",
        ComposeTarget::Js,
        "1.12.1",
        "composable",
        &[],
        &[("Lib.kt", COMPOSABLE)],
    )
}

/// `tests/fixtures/klib_compose/composable_pre24.klib`: the same source compiled by Kotlin 2.3.20
/// and its Compose plugin against Compose runtime 1.9.0, which serialize annotation arguments in
/// the split layout where 2.4 writes one flat list.
pub(crate) fn composable_pre_2_4() -> PathBuf {
    use krusty_test_support::fixture_klib::ComposeTarget;
    compose(
        "2.3.20",
        ComposeTarget::Js,
        "1.9.0",
        "composable",
        &["-Xcontext-parameters"],
        &[("Lib.kt", COMPOSABLE)],
    )
}

/// `tests/fixtures/klib_compose_split_entries/split.klib`: Kotlin/Wasm 2.4.20 with its Compose
/// plugin for the two files beside it.
pub(crate) fn split_entries() -> PathBuf {
    use krusty_test_support::fixture_klib::ComposeTarget;
    compose(
        "2.4.20",
        ComposeTarget::WasmJs,
        "1.12.1",
        "split",
        &[],
        &[
            (
                "First.kt",
                include_str!("../tests/fixtures/klib_compose_split_entries/First.kt"),
            ),
            (
                "Second.kt",
                include_str!("../tests/fixtures/klib_compose_split_entries/Second.kt"),
            ),
        ],
    )
}

/// `tests/fixtures/klib_composable_parameter_flags/host.klib`: Kotlin/Wasm 2.5.0 with its Compose
/// plugin for `Host.kt`.
pub(crate) fn composable_parameter_flags() -> PathBuf {
    use krusty_test_support::fixture_klib::ComposeTarget;
    compose(
        "2.5.0",
        ComposeTarget::WasmJs,
        "1.12.1",
        "host",
        &[],
        &[(
            "Host.kt",
            include_str!("../tests/fixtures/klib_composable_parameter_flags/Host.kt"),
        )],
    )
}

/// `tests/fixtures/klib_compiled_inline/compileInline.klib`: Kotlin/Wasm 2.5.0 with its Compose
/// plugin for `Inline.kt`.
pub(crate) fn compiled_inline() -> PathBuf {
    use krusty_test_support::fixture_klib::ComposeTarget;
    compose(
        "2.5.0",
        ComposeTarget::WasmJs,
        "1.12.1",
        "compileInline",
        &[],
        &[(
            "Inline.kt",
            include_str!("../tests/fixtures/klib_compiled_inline/Inline.kt"),
        )],
    )
}

/// `tests/fixtures/klib_compiled_property/compiledProperty.klib`: Kotlin/Wasm 2.5.0 with its
/// Compose plugin for `Slots.kt`.
pub(crate) fn compiled_property() -> PathBuf {
    use krusty_test_support::fixture_klib::ComposeTarget;
    compose(
        "2.5.0",
        ComposeTarget::WasmJs,
        "1.12.1",
        "compiledProperty",
        &[],
        &[(
            "Slots.kt",
            include_str!("../tests/fixtures/klib_compiled_property/Slots.kt"),
        )],
    )
}

/// `tests/fixtures/klib_compose/composable_constructor.klib`: Kotlin/Wasm 2.4.21 with its Compose
/// plugin for `ComposableConstructor.kt`, compiled as `Holder.kt`.
pub(crate) fn composable_constructor() -> PathBuf {
    use krusty_test_support::fixture_klib::ComposeTarget;
    compose(
        "2.4.21",
        ComposeTarget::WasmJs,
        "1.12.1",
        "composable_constructor",
        &[],
        &[(
            "Holder.kt",
            include_str!("../tests/fixtures/klib_compose/ComposableConstructor.kt"),
        )],
    )
}

/// `tests/fixtures/klib_compiled_member_override/compiledMemberOverride.klib`: Kotlin/Wasm 2.5.0
/// with its Compose plugin for `Library.kt`, a library module with an interface whose composable
/// `render` member a class overrides. The original source was not committed with its archive;
/// `Library.kt` is rebuilt from the archive's declarations and compiles to the same names, types,
/// signatures and trace strings.
pub(crate) fn compiled_member_override() -> PathBuf {
    use krusty_test_support::fixture_klib::ComposeTarget;
    compose(
        "2.5.0",
        ComposeTarget::WasmJs,
        "1.12.1",
        "compiledMemberOverride",
        &[],
        &[(
            "Library.kt",
            include_str!("../tests/fixtures/klib_compiled_member_override/Library.kt"),
        )],
    )
}
