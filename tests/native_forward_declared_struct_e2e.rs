//! A C struct a header only declares, such as `struct __dirstream` behind `DIR`, has a class in the
//! package `cnames.structs` that no KLIB serializes: Kotlin/Native declares it for every struct a
//! library's manifest lists as forward-declared. A program that passes the `CPointer<DIR>` around
//! names that class in the signature of `opendir`, `readdir` and `closedir`.
//!
//! PLATFORM-SPECIFIC: forward declarations and `platform.posix` exist only on Native. kotlinc-native
//! builds and runs the program first; krusty's Native lane must answer the same.
use super::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};

const PROGRAM: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)\n\
import platform.posix.*\n\
\n\
fun box(): String {\n\
    if (opendir(\"/krusty-no-such-directory\") != null) return \"missing directory\"\n\
    val directory = opendir(\"/\") ?: return \"root directory\"\n\
    var entries = 0\n\
    while (readdir(directory) != null) entries++\n\
    if (entries < 2) return \"entries $entries\"\n\
    if (closedir(directory) != 0) return \"close\"\n\
    return \"OK\"\n\
}\n\
\n\
fun main() {\n\
    println(box())\n\
}\n";

#[test]
fn a_forward_declared_struct_pointer_is_passed_between_posix_calls() {
    let reference = common::kotlinc_native_program_in_environment(&[], &[], PROGRAM, &[]);
    assert_eq!(reference, "OK\n", "kotlinc-native's answer");
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let target = krusty_native::NativeTarget::host().expect("host Native target");
    let inputs = [
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(
            root.join("klib/platform/linux_x64/org.jetbrains.kotlin.native.platform.posix"),
        ),
    ];
    let platform = krusty_native::PlatformLibraries::prebuilt(
        krusty::kotlin_version::environment_release(),
        target,
    )
    .expect("the platform libraries");
    let (libraries, _) = krusty_native::NativeKlibInputs::open_with_platform(
        &inputs,
        target,
        krusty::klib_libraries::KlibSignatureLink::default(),
        &platform,
    )
    .map(krusty_native::NativeKlibInputs::into_parts)
    .expect("read the declarations");
    let sources = [krusty::source::SourceInput::kotlin(PROGRAM).with_file_stem("Directories")];
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &sources,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(
            krusty::features::LangFeatures::from_environment(),
            "directories",
        ),
        &mut diags,
    );
    let backend = krusty_native::CraneliftBackend::new(target)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    let artifacts = krusty::compiler::emit_analyzed(
        analysis,
        &["Directories".to_owned()],
        &backend,
        &mut diags,
    );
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
    let image = krusty_native::link_program(
        &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        target,
    )
    .expect("link");
    let output =
        common::native_backend::run_native_image(&image, "ForwardDeclaredStruct", &[], &[])
            .unwrap_or_else(|failure| panic!("Native: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "Native: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .ends_with(&format!("{}OK", krusty::backend::BOX_RESULT_FRAME)));
}
