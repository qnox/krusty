//! An e2e compile gives the JVM provider the release's API level, so a stdlib declaration with
//! `@SinceKotlin` of that release is selected, as kotlinc selects it.
use std::path::PathBuf;

use krusty::kotlin_version::KotlinVersion;
use krusty::language_version::LanguageVersion;

use crate::common;

/// `Char.toCodePoint()` is `@SinceKotlin("2.5")` in the 2.5.0-RC2 stdlib.
const SOURCE: &str = "import kotlin.text.unicode.ExperimentalUnicodeApi\n\
                      import kotlin.text.unicode.toCodePoint\n\
                      @OptIn(ExperimentalUnicodeApi::class)\n\
                      fun codePoint() = 'a'.toCodePoint().code\n";

const RELEASE: KotlinVersion = KotlinVersion::V2_5_0_RC2;

fn stdlib() -> PathBuf {
    common::kotlinc_server::kotlinc_lib_for_release(&RELEASE.to_string())
        .expect("kotlinc 2.5.0-RC2 is provisioned")
        .join("kotlin-stdlib.jar")
}

/// The classes the e2e source-set compile emits for the program at the release's own API level.
fn krusty_classes() -> Option<Vec<(String, Vec<u8>)>> {
    let settings = krusty::language_settings::LanguageSettings::for_release(
        RELEASE,
        LanguageVersion::V2_5,
        None,
        &[],
    )
    .expect("release settings");
    common::source_set_compile::compile(
        &[("Main.kt", SOURCE)],
        &[stdlib()],
        Some(common::jdk_modules().as_path()),
        None,
        None,
        &settings,
    )
}

/// Every error kotlinc 2.5.0-RC2 reports for the program at its own API level.
fn kotlinc_errors() -> Vec<String> {
    let work = common::scratch_dir().expect("scratch directory");
    let main = work.join("Main.kt");
    std::fs::write(&main, SOURCE).expect("write the program");
    let args = vec![
        main.to_string_lossy().into_owned(),
        "-d".to_string(),
        work.join("out").to_string_lossy().into_owned(),
        "-cp".to_string(),
        stdlib().to_string_lossy().into_owned(),
    ];
    let (_, output) =
        common::kotlinc_server::kotlinc_compile_for_release(&RELEASE.to_string(), &args)
            .expect("kotlinc 2.5.0-RC2 runs");
    let _ = std::fs::remove_dir_all(work);
    common::reference_diagnostics::compiler_errors(&output)
        .into_iter()
        .map(|error| format!("{}:{}: {}", error.line, error.column, error.message))
        .collect()
}

#[test]
fn a_declaration_since_the_release_is_selected_at_its_own_api_level() {
    assert_eq!(kotlinc_errors(), Vec::<String>::new());
    let classes = krusty_classes().expect("krusty compiles the program as kotlinc does");
    assert_eq!(
        classes
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["MainKt", "META-INF/main.kotlin_module"]
    );
}
