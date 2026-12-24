//! PLATFORM: JVM kotlinc inlines a lambda body as a method of its own, casting a concrete
//! reference result to the lambda's declared return type (`Function0`, `KFunction`, `KProperty0`,
//! `CharSequence`, etc.) before `areturn` — which after inlining sits inside the lambda frame's
//! closing `nop` and LVT range. Value-class carriers, `null`, and `Any` targets do not cast
//! inside that frame.

use super::common;
use krusty::kotlin_version::{KotlinVersion, KotlincPlatform, Quirk, ReferenceProfile};
use std::path::{Path, PathBuf};

const NON_CONTEXTUAL_SOURCE: &str = include_str!("box_regressions/splicedLambdaResultCast.kt");

#[test]
fn non_contextual_spliced_lambda_reference_casts_match_every_class_artifact() {
    let classes = common::classes_against_kotlinc_module(&[(
        "SplicedLambdaResultCast.kt",
        NON_CONTEXTUAL_SOURCE,
    )]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn non_contextual_spliced_lambda_reference_casts_keep_their_behavior() {
    common::expect_box_same_as_kotlinc(NON_CONTEXTUAL_SOURCE, "SplicedLambdaResultCast");
}

const CONTEXTUAL_SOURCE: &str =
    include_str!("box_regressions/contextualSplicedLambdaResultCast.kt");

#[test]
fn contextual_spliced_lambda_reference_casts_match_every_class_artifact_and_behavior() {
    let releases: Vec<KotlinVersion> = KotlinVersion::supported()
        .into_iter()
        .filter(|&release| {
            !ReferenceProfile::of_release(release).has_on(
                Quirk::ContextualFunctionReferenceUsesReceiverSlot,
                KotlincPlatform::Jvm,
            )
        })
        .collect();
    assert!(
        !releases.is_empty(),
        "expected at least one supported release without ContextualFunctionReferenceUsesReceiverSlot"
    );

    let source = krusty::conformance::prepare_test_source(
        CONTEXTUAL_SOURCE,
        krusty::conformance::TestTarget::Jvm,
    );
    for release in releases {
        let stdlib: PathBuf = common::kotlinc_server::kotlinc_lib_for_release(&release.to_string())
            .unwrap_or_else(|| panic!("the Kotlin {release} distribution"))
            .join("kotlin-stdlib.jar");
        let work = common::scratch_dir().expect("scratch directory");
        let kt_path = work.join("ContextualSplicedLambdaCast.kt");
        std::fs::write(&kt_path, &source).expect("write fixture");
        let kotlinc_out = work.join("out");
        let mut args = vec![kt_path.to_string_lossy().into_owned()];
        args.extend(["-d".to_string(), kotlinc_out.to_string_lossy().into_owned()]);
        args.extend(common::language_directives::kotlinc_args(&source));
        args.extend(["-cp".to_string(), stdlib.to_string_lossy().into_owned()]);
        let (code, diagnostics) =
            common::kotlinc_server::kotlinc_compile_for_release(&release.to_string(), &args)
                .unwrap_or_else(|| panic!("Kotlin {release} compiler"));
        assert_eq!(code, 0, "kotlinc {release} rejected fixture: {diagnostics}");

        let kotlinc_classes = collect_class_files(&kotlinc_out, &kotlinc_out);
        let language = krusty::language_version::LanguageVersion::default_for(release);
        let settings =
            krusty::language_settings::LanguageSettings::for_release(release, language, None, &[])
                .unwrap_or_else(|err| panic!("Kotlin {release} language settings: {err}"));
        let krusty_classes = common::compile_in_process_files_language_settings(
            &[("ContextualSplicedLambdaCast.kt", &source)],
            std::slice::from_ref(&stdlib),
            Some(common::jdk_modules().as_path()),
            &settings,
            Some(language.metadata_version()),
        )
        .unwrap_or_else(|| panic!("Krusty compiles under Kotlin {release}"));

        let mut krusty_class_entries: Vec<(String, Vec<u8>)> = krusty_classes
            .iter()
            .filter(|(name, _)| !name.starts_with("META-INF/"))
            .cloned()
            .collect();
        krusty_class_entries.sort_by(|a, b| a.0.cmp(&b.0));

        let kotlinc_names: Vec<&str> = kotlinc_classes.iter().map(|(n, _)| n.as_str()).collect();
        let krusty_names: Vec<&str> = krusty_class_entries
            .iter()
            .map(|(n, _)| n.as_str())
            .collect();
        assert_eq!(krusty_names, kotlinc_names, "emitted class inventory");

        for ((name, expected), (_, actual)) in
            kotlinc_classes.iter().zip(krusty_class_entries.iter())
        {
            assert_eq!(
                actual,
                expected,
                "class `{name}` bytecode diverged (kotlinc {} vs krusty {})",
                expected.len(),
                actual.len()
            );
        }

        let kotlinc_result = common::run_box(
            &[],
            "ContextualSplicedLambdaCastKt",
            &[kotlinc_out, stdlib.clone(), common::jdk_modules()],
        )
        .expect("run kotlinc box");
        let krusty_result =
            common::run_box(&krusty_classes, "ContextualSplicedLambdaCastKt", &[stdlib])
                .expect("run krusty box");
        let _ = std::fs::remove_dir_all(work);

        assert_eq!(kotlinc_result, "OK");
        assert_eq!(krusty_result, "OK");
    }
}

#[test]
fn run_catching_failure_is_not_cast_to_lambda_return_type() {
    let source = r#"
fun alwaysTrue(): Boolean = true

fun box(): String {
    val r1 = runCatching {
        if (alwaysTrue()) error("boom1")
    }
    val r2 = runCatching {
        if (alwaysTrue()) error("boom2")
        "ok"
    }
    if (r1.exceptionOrNull()?.message != "boom1") return "FAIL 1: $r1"
    if (r2.exceptionOrNull()?.message != "boom2") return "FAIL 2: $r2"
    return "OK"
}
"#;
    common::expect_box_same_as_kotlinc(source, "RunCatchingFailureCast");
}

fn collect_class_files(root: &Path, dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("read class output directory") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            out.extend(collect_class_files(root, &path));
        } else if path.extension().and_then(|e| e.to_str()) == Some("class") {
            let rel = path
                .strip_prefix(root)
                .expect("relative class path")
                .with_extension("")
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = std::fs::read(&path).expect("read class bytes");
            out.push((rel, bytes));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
