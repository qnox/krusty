//! PLATFORM-SPECIFIC: the published kotlinx-coroutines 1.11.0 Native KLIB, whose atomicfu
//! transformation ran in Kotlin 2.2.0.
//!
//! That transformation serialized types it never substituted: `LockFreeTaskQueueCore`'s
//! `atomicArrayOfNulls<Any?>(capacity)` field is typed `AtomicArray<T>` with `AtomicArray`'s own
//! `T`, its constructor call is typed the same way while its class argument is `Any?`, and the
//! `arrayOfNulls<Any?>` call it passes is typed `Array<T?>` with `arrayOfNulls`'s own `T`. Kotlin
//! 2.4.21 writes the substituted types, so only the published library reproduces the shape. A
//! consumer of the library still links and runs those bodies; kotlinc-native reads each such type
//! parameter as its erasure.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const MAIN: &str = r#"import kotlinx.coroutines.internal.LockFreeTaskQueueCore

fun queue(): Any = LockFreeTaskQueueCore<String>(8, false)

fun box(): String = if (queue() is LockFreeTaskQueueCore<*>) "OK" else "fail: not a queue"

fun main() {
    print(box())
}
"#;

#[test]
fn legacy_atomicfu_types_read_as_their_erasure() {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let target = krusty_native::NativeTarget::host().expect("host Native target");
    let konan = target
        .konan_name()
        .expect("the host is a Kotlin/Native target")
        .replace('_', "");
    let coroutines = krusty::toolchain::ensure_maven_artifact(
        "org.jetbrains.kotlinx",
        &format!("kotlinx-coroutines-core-{konan}"),
        "1.11.0",
        "klib",
    )
    .expect("provision the published kotlinx-coroutines 1.11.0 KLIB");
    let atomicfu =
        krusty::toolchain::atomicfu_klib(krusty::compilation_target::CompilationTarget::Native)
            .expect("provision the atomicfu runtime KLIB")
            .expect("Native has an atomicfu runtime KLIB");
    assert_eq!(
        common::kotlinc_native_friend_program_against(&[&coroutines, &atomicfu], &[0], MAIN),
        "OK",
        "unexpected kotlinc-native result"
    );

    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::friend(coroutines),
        KlibLibraryInput::dependency(atomicfu),
    ])
    .expect("read the coroutines library's declarations");
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &[krusty::source::SourceInput::kotlin(MAIN).with_file_stem("Main")],
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(krusty::features::LangFeatures::new(), "consumer"),
        &mut diags,
    );
    let backend = krusty_native::CraneliftBackend::new(target).verified();
    let artifacts =
        krusty::compiler::emit_analyzed(analysis, &["Main".to_owned()], &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diag| diag.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let objects = artifacts
        .into_iter()
        .filter_map(|(name, bytes)| name.ends_with(".o").then_some(bytes))
        .collect::<Vec<_>>();
    assert!(!objects.is_empty());
    let image = krusty_native::link_program(
        &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        target,
    )
    .unwrap();
    let output = common::native_backend::run_native_image(&image, "LegacyAtomicfuTypes", &[], &[])
        .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "Native consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "OK");
    assert_eq!(output.stderr, Vec::<u8>::new());
}
