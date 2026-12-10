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

#[test]
fn field_of_a_var_accessor_proves_nothing() {
    const SRC: &str = "class Holder {\n\
    var member: String? = \"\"\n\
        get() = if (field != null) field.length.toString() else null\n\
}\n";
    assert_eq!(diags(SRC), vec![expected_unsafe_call("String?")]);
}
