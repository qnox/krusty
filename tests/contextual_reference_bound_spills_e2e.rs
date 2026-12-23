//! Contextual callable references spill bound context arguments and bound extension receivers
//! into temporary locals ahead of the target call in `invoke` when multiple contexts or a bound
//! extension receiver are bound, and emit them directly when a single context has no bound
//! receiver or only a dispatch receiver is present.

use super::common;
use krusty::kotlin_version::{KotlinVersion, KotlincPlatform, Quirk, ReferenceProfile};

const SRC: &str = include_str!("box_regressions/contextualReferenceBoundSpills.kt");

#[test]
fn contextual_reference_bound_argument_spills_match_kotlinc() {
    let releases: Vec<KotlinVersion> = KotlinVersion::supported()
        .into_iter()
        .filter(|&release| {
            !ReferenceProfile::of_release(release).has_on(
                Quirk::JvmContextualReferenceBindingSeveralValuesCrashes,
                KotlincPlatform::Jvm,
            )
        })
        .collect();
    assert!(
        !releases.is_empty(),
        "expected at least one supported release without JvmContextualReferenceBindingSeveralValuesCrashes"
    );

    for release in releases {
        let stdlib = common::kotlinc_server::kotlinc_lib_for_release(&release.to_string())
            .unwrap_or_else(|| panic!("the Kotlin {release} distribution"))
            .join("kotlin-stdlib.jar");
        let work = common::scratch_dir().expect("contextual reference fixture directory");
        let source = work.join("ContextualReferenceBoundSpills.kt");
        std::fs::write(&source, SRC).expect("write reference fixture");
        let output = work.join("out");
        let mut args = vec![
            source.to_string_lossy().into_owned(),
            "-d".to_string(),
            output.to_string_lossy().into_owned(),
            "-cp".to_string(),
            stdlib.to_string_lossy().into_owned(),
        ];
        args.extend(common::language_directives::kotlinc_args(SRC));
        let (code, diagnostics) =
            common::kotlinc_server::kotlinc_compile_for_release(&release.to_string(), &args)
                .unwrap_or_else(|| panic!("the Kotlin {release} compiler"));
        assert_eq!(
            code, 0,
            "kotlinc {release} rejected the fixture: {diagnostics}"
        );

        let language = krusty::language_version::LanguageVersion::default_for(release);
        let settings =
            krusty::language_settings::LanguageSettings::for_release(release, language, None, &[])
                .unwrap_or_else(|err| panic!("Kotlin {release} language settings: {err}"));
        let krusty_classes = common::compile_in_process_files_language_settings(
            &[("ContextualReferenceBoundSpills.kt", SRC)],
            std::slice::from_ref(&stdlib),
            Some(common::jdk_modules().as_path()),
            &settings,
            Some(language.metadata_version()),
        )
        .unwrap_or_else(|| {
            panic!("Krusty compiles ContextualReferenceBoundSpills under Kotlin {release}")
        });

        for class in [
            "Cls",
            "ContextualReferenceBoundSpillsKt",
            "ContextualReferenceBoundSpillsKt$box$1$two$1",
            "ContextualReferenceBoundSpillsKt$box$1$eBound$1",
            "ContextualReferenceBoundSpillsKt$box$1$eUnbound$1",
            "ContextualReferenceBoundSpillsKt$box$1$mBound$1",
            "ContextualReferenceBoundSpillsKt$box$1$mUnbound$1",
            "ContextualReferenceBoundSpillsKt$box$1$s$1",
        ] {
            let reference_bytes = std::fs::read(output.join(format!("{class}.class")))
                .unwrap_or_else(|err| panic!("missing kotlinc class {class}: {err}"));
            let (_, krusty_bytes) = krusty_classes
                .iter()
                .find(|(name, _)| name == class)
                .unwrap_or_else(|| panic!("missing Krusty class {class}"));
            assert_eq!(
                krusty_bytes, &reference_bytes,
                "ContextualReferenceBoundSpills/{class} bytecode differs from kotlinc {release} (krusty {} bytes, kotlinc {} bytes)",
                krusty_bytes.len(),
                reference_bytes.len(),
            );
        }

        let reference = common::run_box(
            &[],
            "ContextualReferenceBoundSpillsKt",
            &[output, stdlib.clone(), common::jdk_modules()],
        )
        .expect("run kotlinc-built box fixture");
        let _ = std::fs::remove_dir_all(work);
        assert_eq!(reference, "OK");

        let krusty = common::run_box(
            &krusty_classes,
            "ContextualReferenceBoundSpillsKt",
            &[stdlib],
        )
        .expect("run Krusty-built box fixture");
        assert_eq!(krusty, "OK");
    }
}
