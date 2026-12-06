//! Under `+NoWhenBranchMatchedExceptionWithMessage` an exhaustive subject `when` without an `else`
//! fails by passing its subject to `kotlin.internal.throwNoWhenBranchMatchedException`; a release
//! without the feature keeps the plain `NoWhenBranchMatchedException()`. Each release's output is
//! compared with kotlinc's own build of the same program against that release's stdlib.
use std::path::PathBuf;

use krusty::kotlin_version::KotlinVersion;

use crate::common;

const SOURCE: &str = "sealed interface S\n\
                      class K : S\n\
                      class L : S\n\
                      fun value(s: S): Int = when (s) {\n\
                      \x20   is K -> 1\n\
                      \x20   is L -> 2\n\
                      }\n\
                      fun statement(s: S, out: IntArray) {\n\
                      \x20   when (val subject = s) {\n\
                      \x20       is K -> out[0] = 1\n\
                      \x20       is L -> out[0] = 2\n\
                      \x20   }\n\
                      }\n\
                      fun flag(b: Boolean): Int = when (b) {\n\
                      \x20   true -> 1\n\
                      \x20   false -> 0\n\
                      }\n\
                      fun subjectless(x: Int): Int = when {\n\
                      \x20   x > 0 -> 1\n\
                      \x20   else -> 0\n\
                      }\n\
                      fun withElse(s: S): Int = when (s) {\n\
                      \x20   is K -> 1\n\
                      \x20   else -> 0\n\
                      }\n";

/// The `kotlin-stdlib.jar` of the kotlinc distribution for `release`.
fn stdlib(release: KotlinVersion) -> PathBuf {
    common::kotlinc_server::kotlinc_lib_for_release(&release.to_string())
        .unwrap_or_else(|| panic!("kotlinc {release} is provisioned"))
        .join("kotlin-stdlib.jar")
}

fn krusty_facade(
    release: KotlinVersion,
    library_release: KotlinVersion,
    metadata_version: Option<[i32; 3]>,
) -> Vec<u8> {
    let language = krusty::language_version::LanguageVersion::default_for(release);
    let settings =
        krusty::language_settings::LanguageSettings::for_release(release, language, None, &[])
            .expect("release settings");
    let files = common::source_set_compile::compile(
        &[("Main.kt", SOURCE)],
        &[stdlib(library_release)],
        Some(common::jdk_modules().as_path()),
        None,
        metadata_version,
        &settings,
    )
    .expect("krusty compiles the program");
    files
        .into_iter()
        .find(|(name, _)| name.trim_end_matches(".class") == "MainKt")
        .expect("the file facade is emitted")
        .1
}

fn kotlinc_facade(release: KotlinVersion, library_release: KotlinVersion) -> Vec<u8> {
    let release_name = release.to_string();
    let work = common::scratch_dir().expect("scratch directory");
    let main = work.join("Main.kt");
    std::fs::write(&main, SOURCE).expect("write the program");
    let output = work.join("out");
    let args = vec![
        main.to_string_lossy().into_owned(),
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-no-stdlib".to_string(),
        "-cp".to_string(),
        stdlib(library_release).to_string_lossy().into_owned(),
    ];
    let (code, diagnostics) =
        common::kotlinc_server::kotlinc_compile_for_release(&release_name, &args)
            .unwrap_or_else(|| panic!("kotlinc {release_name} is unavailable"));
    assert_eq!(
        code, 0,
        "kotlinc {release_name} rejected the program: {diagnostics}"
    );
    let facade = std::fs::read(output.join("MainKt.class")).expect("kotlinc emits the facade");
    let _ = std::fs::remove_dir_all(work);
    facade
}

fn mentions(class: &[u8], name: &str) -> bool {
    class
        .windows(name.len())
        .any(|window| window == name.as_bytes())
}

#[test]
fn an_exhaustive_subject_when_passes_its_subject_to_the_failure_function_from_2_5() {
    let release = KotlinVersion::V2_5_0;
    let krusty = krusty_facade(release, release, Some([2, 5, 0]));
    let kotlinc = kotlinc_facade(release, release);
    assert!(mentions(&kotlinc, "throwNoWhenBranchMatchedException"));
    assert!(!mentions(&kotlinc, "kotlin/NoWhenBranchMatchedException"));
    assert!(krusty == kotlinc, "MainKt differs from kotlinc {release}");
}

#[test]
fn a_release_without_the_feature_keeps_the_plain_exception() {
    let release = KotlinVersion::V2_4_21;
    let krusty = krusty_facade(release, release, None);
    let kotlinc = kotlinc_facade(release, release);
    assert!(mentions(&kotlinc, "kotlin/NoWhenBranchMatchedException"));
    assert!(!mentions(&kotlinc, "throwNoWhenBranchMatchedException"));
    assert!(krusty == kotlinc, "MainKt differs from kotlinc {release}");
}

#[test]
fn the_2_5_compiler_can_use_a_library_without_the_failure_helper() {
    let compiler = KotlinVersion::V2_5_0;
    let library = KotlinVersion::V2_4_21;
    let krusty = krusty_facade(compiler, library, Some([2, 5, 0]));
    let kotlinc = kotlinc_facade(compiler, library);
    assert!(mentions(&kotlinc, "kotlin/NoWhenBranchMatchedException"));
    assert!(!mentions(&kotlinc, "throwNoWhenBranchMatchedException"));
    assert!(
        krusty == kotlinc,
        "MainKt differs from kotlinc with the earlier library"
    );
}
