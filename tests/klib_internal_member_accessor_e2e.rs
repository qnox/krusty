//! PLATFORM-SPECIFIC: the Native consumer imports an official KLIB whose bodies call property
//! setters. The portable program is `tests/box_regressions/sameLibraryPropertySetter.kt`.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const LIBRARY: &str = include_str!("box_regressions/sameLibraryPropertySetter.kt");
const OBJECT_LIBRARY: &str = include_str!("box_regressions/sameLibraryInternalObjectProperty.kt");

const CONSUMER: &str = "\
fun box(): String {
    val slot = Slot()
    fill(slot, 7, \"x\")
    if (slot.value != 7 || slot.label != \"x\") return \"fill\"
    val derived = Derived()
    bump(derived, 3)
    if (derived.count != 4) return \"bump\"
    if (content() != 20) return \"internal\"
    return \"OK\"
}
";

const OBJECT_CONSUMER: &str = "\
fun box(): String {
    if (run(1) != -1) return \"unarmed\"
    arm { it + 1 }
    if (run(1) != 2) return \"armed\"
    if (run(5) != 7) return \"counted\"
    return \"OK\"
}
";

#[test]
fn library_bodies_call_dependency_property_setters() {
    library_bodies_run_natively(LIBRARY, CONSUMER, "SameLibraryPropertySetter");
}

#[test]
fn library_bodies_read_the_internal_properties_of_an_internal_object() {
    library_bodies_run_natively(
        OBJECT_LIBRARY,
        OBJECT_CONSUMER,
        "SameLibraryInternalObjectProperty",
    );
}

fn library_bodies_run_natively(library_source: &str, consumer_body: &str, stem: &str) {
    let Some(_) = std::env::var_os("KRUSTY_KOTLIN_NATIVE") else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let consumer = format!("package fixture\n{consumer_body}");
    common::expect_box_ok_with_stdlib(library_source, &format!("{stem}Oracle"));
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE")
        .map(std::path::PathBuf::from)
        .expect("the caller requires an official Native distribution");
    let work = common::scratch_dir().expect("allocate property-setter producer directory");
    let source = work.join("PropertySetter.kt");
    // The shared program's `box` is the single-module oracle. The producer library exports
    // functions; this consumer supplies the entry.
    let native_library = library_source;
    let producer = native_library
        .split_once("\nfun box():")
        .expect("the shared program declares box")
        .0;
    std::fs::write(&source, producer).unwrap();
    let library = work.join("setters");
    common::kotlinc_native_library(&[&source], &[], &library);
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the serialized library");
    let inputs = [krusty::source::SourceInput::kotlin(&consumer).with_file_stem("Consumer")];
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
    let target = krusty_native::NativeTarget::host().expect("host Native target");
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
    let output = common::native_backend::run_native_image(&image, stem, &[], &[])
        .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "Native consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}OK", krusty::backend::BOX_RESULT_FRAME)
    );
    assert_eq!(output.stderr, Vec::<u8>::new());
    std::fs::remove_dir_all(work).unwrap();
}
