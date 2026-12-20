//! PLATFORM-SPECIFIC: the Native consumer imports kotlinx.serialization 1.9.0's published Native
//! KLIBs, which Kotlin 2.2 produced. That producer serializes the smart cast of a stable member
//! property as the bare getter call, with no `IMPLICIT_CAST`, where the Kotlin 2.5 producer of the
//! shared regression `klibStablePropertyNullTest.kt` serializes the cast: `StreamingJsonEncoder`'s
//! initializer reads `modeReuseCache[i]` after `modeReuseCache != null`.

use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const CONSUMER: &str = r#"import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json

fun box(): String = Json.encodeToString(ULong.serializer(), 5uL)
"#;

fn native_target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linuxx64"),
        ("linux", "aarch64") => Some("linuxarm64"),
        ("macos", "x86_64") => Some("macosx64"),
        ("macos", "aarch64") => Some("macosarm64"),
        _ => None,
    }
}

#[test]
fn a_library_body_reads_a_null_tested_member_property_without_a_serialized_cast() {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let Some(target) = native_target() else {
        return;
    };
    let artifact = |name: &str| {
        krusty::toolchain::ensure_maven_artifact(
            "org.jetbrains.kotlinx",
            &format!("{name}-{target}"),
            "1.9.0",
            "klib",
        )
        .expect("provision the pinned Native serialization KLIB")
    };
    let core = artifact("kotlinx-serialization-core");
    let json = artifact("kotlinx-serialization-json");

    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(core),
        KlibLibraryInput::dependency(json),
    ])
    .expect("read the serialized libraries");
    let inputs = [krusty::source::SourceInput::kotlin(CONSUMER).with_file_stem("Consumer")];
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(
            krusty::features::LangFeatures::from_environment(),
            "consumer",
        ),
        &mut diags,
    );
    let host = krusty_native::NativeTarget::host().expect("host Native target");
    let backend = krusty_native::CraneliftBackend::new(host)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    let _ =
        krusty::compiler::emit_analyzed(analysis, &["Consumer".to_owned()], &backend, &mut diags);
    // `StreamingJsonEncoder.<init>` lowers, and so do the `classDiscriminator` extension and
    // `printQuoted`'s `super` call. The encoder's `encodePolymorphically` still reaches
    // `readPolymorphicJson`, whose constructor has no exact external handle, so the program has
    // this one remaining decline; it is the next gap and this test moves to running the program
    // against kotlinc-native when it closes.
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diag| diag.msg.as_str())
            .collect::<Vec<_>>(),
        vec![
            "cannot lower a selected KLIB dependency body: the KLIB body of \
             `kotlinx.serialization.json.Json.encodeToString` (it reaches the KLIB body of \
             `kotlinx.serialization.json.internal.readPolymorphicJson` (its serialized declaration \
             disagrees with the selected one: an authenticated constructor has no exact \
             constructor external handle))"
        ]
    );
}
