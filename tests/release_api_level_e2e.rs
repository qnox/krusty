//! An e2e compile gives the JVM provider the release's API level, so a stdlib declaration newer
//! than `-api-version` is withheld and one at or below it is selected, as kotlinc does.
use krusty::kotlin_version::KotlinVersion;
use krusty::language_version::LanguageVersion;

use crate::common;

/// `Char.toCodePoint()` is `@SinceKotlin("2.5")` in the 2.5.0-RC2 stdlib.
const SOURCE: &str = "import kotlin.text.unicode.ExperimentalUnicodeApi\n\
                      import kotlin.text.unicode.toCodePoint\n\
                      @OptIn(ExperimentalUnicodeApi::class)\n\
                      fun codePoint() = 'a'.toCodePoint().code\n";

fn compiles(api_version: Option<LanguageVersion>) -> bool {
    let release = KotlinVersion::V2_5_0_RC2;
    let stdlib = common::kotlinc_server::kotlinc_lib_for_release(&release.to_string())
        .expect("kotlinc 2.5.0-RC2 is provisioned")
        .join("kotlin-stdlib.jar");
    let settings = krusty::language_settings::LanguageSettings::for_release(
        release,
        LanguageVersion::V2_5,
        api_version,
        &[],
    )
    .expect("release settings");
    common::source_set_compile::compile(
        &[("Main.kt", SOURCE)],
        &[stdlib],
        Some(common::jdk_modules().as_path()),
        None,
        None,
        &settings,
    )
    .is_some()
}

#[test]
fn a_declaration_since_the_api_level_is_selected() {
    assert!(compiles(None));
}

#[test]
fn a_declaration_newer_than_the_api_level_is_withheld() {
    assert!(!compiles(Some(LanguageVersion::V2_4)));
}
