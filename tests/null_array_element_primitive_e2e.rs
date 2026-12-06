//! A null `Array<Int?>` element stays null for a reference consumer and throws when a primitive
//! consumer unboxes it.

use super::common;

#[test]
fn a_null_array_element_throws_only_for_a_primitive_consumer() {
    common::expect_box_ok_with_stdlib(
        r#"
fun primitive(n: Int): Int = n

fun box(): String {
    val a = arrayOfNulls<Int>(1)
    val as_reference: Any? = a[0]
    if (as_reference != null) return "FAIL reference"
    return try {
        primitive(a[0] as Int).toString()
    } catch (e: NullPointerException) {
        "OK"
    }
}
"#,
        "NullArrayElementPrimitive",
    );
}
