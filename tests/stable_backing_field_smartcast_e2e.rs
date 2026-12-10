//! The `field` of a `val` accessor is a stable smart-cast path, as kotlinc has it; the `field` of a
//! `var` can change between reads and proves nothing.

use super::common;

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

/// The `file:line` of every error each compiler reports for `source`, kotlinc's first.
/// A smart cast kotlinc names impossible is an unsafe call in krusty, so neither the wording nor
/// the column is compared; the lines both reject are.
fn error_positions(source: &str) -> (Vec<String>, Vec<String>) {
    let result = common::compiler_diagnostics(&[("Main.kt", source)], &[common::stdlib_jar()]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let positions = |output: &str| {
        common::compiler_errors(output)
            .iter()
            .map(|error| format!("{}:{}", error.file, error.line))
            .collect::<Vec<_>>()
    };
    (
        positions(&result.reference_stderr),
        positions(&krusty_output),
    )
}

#[test]
fn field_of_a_var_accessor_proves_nothing() {
    const SRC: &str = "class Holder {\n\
    var member: String? = \"\"\n\
        get() = if (field != null) field.length.toString() else null\n\
}\n";
    let (kotlinc, krusty) = error_positions(SRC);
    assert_eq!(kotlinc, vec!["Main.kt:3".to_string()]);
    assert_eq!(krusty, kotlinc);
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
    let (kotlinc, krusty) = error_positions(SRC);
    assert_eq!(kotlinc, vec!["Main.kt:6".to_string()]);
    assert_eq!(krusty, kotlinc);
}
