//! Bytecode and runtime parity against kotlinc for inherited interface default forwarders
//! carrying `vararg` parameters (`ACC_VARARGS` and generic vararg signature wildcards).

use super::common;

const SOURCE: &str = include_str!("box_regressions/inheritedDefaultForwarderVarargs.kt");

#[test]
fn inherited_default_forwarder_varargs_match_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("InheritedDefaultForwarderVarargs.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn inherited_default_forwarder_varargs_run() {
    common::expect_box_ok_files_with_stdlib(
        &[("InheritedDefaultForwarderVarargs.kt", SOURCE)],
        "InheritedDefaultForwarderVarargs",
    );
}

#[test]
fn value_class_inherited_default_vararg_forwarders_match_kotlinc_bytes() {
    const SRC: &str = r#"
interface VIn<in E>

private class BoxVIn : VIn<String>

interface VarargIface<T> {
    fun trailing(vararg xs: String): Int = xs.size
    fun middle(vararg xs: String, tail: Int): Int = xs.size + tail
    fun varianceIn(vararg xs: VIn<T>): Int = xs.size
    fun arrayIn(xs: Array<VIn<T>>): Int = xs.size
}

@JvmInline
value class ValueVarargImpl(val v: Int) : VarargIface<String>

fun box(): String {
    val v = ValueVarargImpl(1)
    if (v.trailing("a", "b") != 2) return "fail trailing"
    if (v.middle("a", tail = 4) != 5) return "fail middle"
    if (v.varianceIn(BoxVIn()) != 1) return "fail in"
    if (v.arrayIn(arrayOf(BoxVIn())) != 1) return "fail arr"
    return "OK"
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("ValueVarargImpl.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_same_as_kotlinc(SRC, "ValueVarargImplBox");
}
