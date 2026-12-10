//! The `field` of a `val` accessor is a stable smart-cast path, as kotlinc has it; the `field` of a
//! `var` can change between reads and proves nothing.

use super::common;
use super::diagnostics_parity_support::expected_unsafe_call;

fn diags(src: &str) -> Vec<String> {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    common::front_end_diagnostics(src, &[stdlib], Some(jdk.as_path()))
}

#[test]
fn field_of_a_val_getter_is_smart_cast_after_a_null_check() {
    const SRC: &str = "val top: Int? = 0\n\
    get() {\n\
        if (field != null) return field.inc()\n\
        return null\n\
    }\n\
class Holder {\n\
    val member: String? = \"\"\n\
        get() = if (field != null) field.length.toString() else null\n\
}\n";
    assert_eq!(diags(SRC), Vec::<String>::new());
}

/// kotlinc rejects a read of a `var` accessor's `field` after a null check as an impossible smart
/// cast (its field can change between the reads); krusty reports the same read at the same line as
/// an unsafe call. The test pins both complete outputs, so a change to either one fails here.
#[test]
fn field_of_a_var_accessor_proves_nothing() {
    const SRC: &str = "class Holder {\n\
    var member: String? = \"\"\n\
        get() = if (field != null) field.length.toString() else null\n\
}\n";
    let result = common::compiler_diagnostics(&[("Main.kt", SRC)], &[common::stdlib_jar()]);
    let lines = |output: &str| {
        common::compiler_errors(output)
            .iter()
            .map(|error| format!("{}:{}", error.file, error.line))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lines(&result.reference_stderr),
        vec!["Main.kt:3".to_string()]
    );
    assert_eq!(
        lines(&format!("{}{}", result.krusty_stderr, result.krusty_stdout)),
        vec!["Main.kt:3".to_string()]
    );
    assert_eq!(diags(SRC), vec![expected_unsafe_call("String?")]);
}

#[test]
fn an_accessor_nested_in_a_getter_does_not_read_the_outer_fields_proof() {
    const SRC: &str = "val outer: Int? = 0\n\
    get() {\n\
        if (field != null) {\n\
            val nested = object {\n\
                val inner: Int? = null\n\
                    get() = field.inc()\n\
            }\n\
            return field.inc()\n\
        }\n\
        return null\n\
    }\n";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", SRC)],
        &[common::stdlib_jar().to_string_lossy().into_owned()],
    );
}
