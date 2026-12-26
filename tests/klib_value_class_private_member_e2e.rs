//! PLATFORM-SPECIFIC: the Native consumer lowers the bodies of the Kotlin/Native standard library
//! KLIB that the distribution ships. The portable program is
//! `tests/box_regressions/durationWholeNanosecondsBesideNanosecondsFactory.kt`.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};

const PROGRAM: &str =
    include_str!("box_regressions/durationWholeNanosecondsBesideNanosecondsFactory.kt");

/// `Duration.inWholeNanoseconds` reaches the value class's private `isInNanos` from a member of the
/// class; `Long.nanoseconds` reaches it from the companion's `fromRawValue`, in another support
/// unit. Both units declare the class for the call.
#[test]
fn a_value_class_private_member_is_declared_for_every_class_that_calls_it() {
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
    let inputs = [krusty::source::SourceInput::kotlin(PROGRAM).with_file_stem("Consumer")];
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
    let backend = krusty_native::CraneliftBackend::new(target)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    let artifacts =
        krusty::compiler::emit_analyzed(analysis, &["Consumer".to_owned()], &backend, &mut diags);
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
    let output =
        common::native_backend::run_native_image(&image, "DurationPrivateMember", &[], &[])
            .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "Native consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .ends_with(&format!("{}OK", krusty::backend::BOX_RESULT_FRAME)));
}
