//! A Java type parameter bound to a primitive is the boxed platform type, through an inherited
//! Java supertype as well as on the class itself.

use super::common;

const SOURCE: &str = include_str!("box_regressions/primitiveElementOfJavaListStaysPlatform.kt");

#[test]
fn a_primitive_java_list_element_is_read_without_a_check() {
    common::byte_diff_against_kotlinc_cp(
        "PrimitivePlatformElement",
        SOURCE,
        "PrimitivePlatformElementKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("PrimitivePlatformElementKt differs from kotlinc: {diff}"));
}
