//! An `override` that matches nothing is `NOTHING_TO_OVERRIDE` and one of a final member is
//! `OVERRIDING_FINAL_MEMBER`: with diagnostic names rendered, krusty prints kotlinc's complete
//! errors, name, message and position.

use super::common;

#[test]
fn an_override_of_nothing_is_nothing_to_override() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class A { open fun f() {} }\nclass B : A() {\n    override fun g() {}\n}\n",
    )]);
}

#[test]
fn an_override_with_a_candidate_lists_it() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class A { open fun f(x: Int) {} }\nclass B : A() {\n    override fun f(x: String) {}\n}\n",
    )]);
}

#[test]
fn an_override_of_a_final_property_is_overriding_final_member() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class A { val p: Int = 1 }\nclass B : A() {\n    override val p: Int = 2\n}\n",
    )]);
}

#[test]
fn only_matched_overrides_reject_written_default_values() {
    let source = r#"interface Base {
    fun withDefault(value: Int = 0): Int
    fun withoutDefault(value: Int): Int
}
class Child : Base {
    override fun withDefault(value: Int = 1): Int = value
    override fun withoutDefault(value: Int = 2): Int = value
    override fun missing(value: Int = 3): Int = value
}
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Defaults.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_owned()],
    );
    assert_eq!(
        result
            .reference_stderr
            .matches("[DEFAULT_VALUE_NOT_ALLOWED_IN_OVERRIDE]")
            .count(),
        2
    );
    common::expect_identical_rejection(&result, "overriding parameter defaults");
}
