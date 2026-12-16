use super::common;

#[test]
fn java_lang_package_still_resolves_the_kotlin_string_when_written_qualified() {
    // An unqualified `String` inside `package java.lang` is the Java class, as kotlinc resolves it
    // (`expected 'java.lang.String', actual 'kotlin.String'`), so the program names the Kotlin one.
    const SOURCE: &str = r#"
        package java.lang

        object Math {
            const val OK: kotlin.String = "OK"
        }

        fun box(): kotlin.String = Math.OK
    "#;

    common::expect_front_end_ok_files_with_stdlib(
        &[SOURCE],
        "platform classifiers must be canonical in both frontend passes",
    );
}

#[test]
fn an_unqualified_string_in_package_java_lang_is_the_java_class() {
    const SOURCE: &str = r#"package java.lang

object Math {
    const val OK: String = "OK"
}

fun box(): String = Math.OK
"#;

    common::assert_error_blocks_match_kotlinc(&[("Math.kt", SOURCE)], &[]);
}
