//! `expr as? target` lowers via kotlinc's `irLetS(..., Any?)` + `lowerInstanceOf` shape.
use super::common;

const PROGRAM: &str = include_str!("box_regressions/safeCastNullCheckAndTemporary.kt");

const VALUE_CLASS_SAFE_CAST: &str = r#"// WITH_STDLIB
@JvmInline
value class V(val x: Int)
fun makeV(): V = V(1)
fun makeVNull(flag: Boolean): V? = if (flag) V(2) else null

fun vParamAsAny(v: V): Any? = v as? Any
fun vParamAsV(v: V): V? = v as? V
fun vCallAsAny(): Any? = makeV() as? Any
fun vCallAsV(): V? = makeV() as? V
fun vNullCallAsV(flag: Boolean): V? = makeVNull(flag) as? V
fun vNullParamAsV(v: V?): V? = v as? V
fun vNullParamAsAny(v: V?): Any? = v as? Any

fun box(): String {
    if (vParamAsAny(V(1)) != V(1)) return "fail 1"
    if (vParamAsV(V(1)) != V(1)) return "fail 2"
    if (vCallAsAny() != V(1)) return "fail 4"
    if (vCallAsV() != V(1)) return "fail 5"
    if (vNullCallAsV(true) != V(2) || vNullCallAsV(false) != null) return "fail 6"
    if (vNullParamAsV(V(3)) != V(3) || vNullParamAsV(null) != null) return "fail 7"
    if (vNullParamAsAny(V(4)) != V(4) || vNullParamAsAny(null) != null) return "fail 8"
    return "OK"
}
"#;

#[test]
fn safe_cast_null_check_and_temporary_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc_jdk(
        "SafeCastNullCheckAndTemporary",
        PROGRAM,
        &["SafeCastNullCheckAndTemporaryKt", "Obj"],
    );
    common::expect_box_same_as_kotlinc(PROGRAM, "SafeCastNullCheckAndTemporary");
}

#[test]
fn value_class_safe_cast_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc_jdk(
        "ValueClassSafeCast",
        VALUE_CLASS_SAFE_CAST,
        &["ValueClassSafeCastKt", "V"],
    );
    common::expect_box_same_as_kotlinc(VALUE_CLASS_SAFE_CAST, "ValueClassSafeCast");
}

#[test]
fn unboxed_value_class_safe_cast_to_carrier_primitive_returns_null() {
    let source = r#"// WITH_STDLIB
interface X
@JvmInline
value class Z(val value: Int) : X
fun <T> test(t: T) where T : X, T : Z = t as? Int
fun box(): String = if (test(Z(42)) != null) "fail" else "OK"
"#;
    common::expect_box_same_as_kotlinc(source, "SafeAsOfTypeParameterWithInlineClassBound");
}
