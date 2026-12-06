//! `+ExplicitInlineValueClassesSyntax` (Kotlin 2.5): `inline value class` and `value inline class`
//! declare an inline value class with no `@JvmInline`.

use super::common;
use krusty::kotlin_version::KotlinVersion;
use krusty::language_version::LanguageVersion;

const PROGRAM: &str = include_str!("box_regressions/ExplicitInlineValueClassSyntax.kt");

#[test]
fn explicit_inline_value_classes_box_under_2_5_rc2() {
    let settings = krusty::language_settings::LanguageSettings::for_release(
        KotlinVersion::V2_5_0_RC2,
        LanguageVersion::V2_5,
        None,
        &[],
    )
    .expect("2.5.0-RC2 language settings");
    let classes = common::compile_in_process_files_language_settings(
        &[("Main.kt", PROGRAM)],
        &[common::stdlib_jar()],
        Some(&common::jdk_modules()),
        &settings,
        None,
    )
    .expect("krusty compiles the program under 2.5.0-RC2");
    let box_class = common::find_box_class(&classes).expect("a box class");
    let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()]);
    assert_eq!(result.as_deref(), Some("OK"));
}
