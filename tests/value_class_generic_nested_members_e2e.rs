//! A value class whose carrier is declared as a type parameter bounded by another value class
//! (`A<T : Inner<String>>(val inner: T)`) is a generic value to kotlinc's synthesized members: they
//! box it with the bound's `box-impl` and compare and render it as an object, instead of calling the
//! bound's own `equals-impl0` / `toString-impl`.

use super::common;

const SRC: &str = "@JvmInline value class Inner<T : String>(val result: T)\n\
    @JvmInline value class A<T : Inner<String>>(val inner: T)\n";

#[test]
fn synthesized_members_box_a_type_parameter_carrier() {
    let built = common::compare_with_kotlinc_plugin(
        "GenericNestedMembers",
        SRC,
        "A",
        &[common::stdlib_jar()],
        "1.8",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    for method in [
        "public static java.lang.String toString-impl(java.lang.String)",
        "public static boolean equals-impl(java.lang.String, java.lang.Object)",
        "public static final boolean equals-impl0(java.lang.String, java.lang.String)",
    ] {
        let reference = common::method_instructions(&built.reference, method);
        assert!(!reference.is_empty(), "kotlinc writes {method}");
        assert_eq!(
            common::method_instructions(&built.krusty, method),
            reference,
            "{method}"
        );
    }
}

#[test]
fn a_type_parameter_carrier_renders_and_compares_through_its_box() {
    let src = format!(
        "{SRC}fun box(): String {{\n\
         \x20   val a = A<Inner<String>>(Inner(\"x\"))\n\
         \x20   if (a.toString() != \"A(inner=Inner(result=x))\") return a.toString()\n\
         \x20   if (a != A<Inner<String>>(Inner(\"x\"))) return \"fail equal\"\n\
         \x20   if (a == A<Inner<String>>(Inner(\"y\"))) return \"fail different\"\n\
         \x20   return \"OK\"\n}}\n"
    );
    assert_eq!(common::expect_box_run_with_stdlib(&src, "Main"), "OK");
}
