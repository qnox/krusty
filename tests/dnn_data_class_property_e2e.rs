//! A data class property or bounded type parameter typed with `T & Any` preserves non-null
//! bounds across resolution and lowers without a null branch or missing parameter assertion.

use super::common;

const SOURCE: &str = "data class DnnProperty<T>(val data: T & Any)\n\
                      data class DnnBound<T, U : T & Any>(val x: U, val y: T & Any)\n\
                      data class DnnExplicitBound<T : CharSequence?, U : T & Any, V : U>(\n\
                          val x: U,\n\
                          val y: V,\n\
                          val z: T & Any,\n\
                      )\n\
                      data class DnnMultiBound<T>(val x: T & Any) where T : CharSequence?, T : Runnable?\n\
                      fun <T, U : T & Any> idDnn(x: U): U = x\n\
                      fun <T : CharSequence?, U : T & Any> idDnnBound(x: U): U = x\n";

#[test]
fn dnn_data_class_properties_and_bounds_match_kotlinc() {
    for class in [
        "DnnProperty",
        "DnnBound",
        "DnnExplicitBound",
        "DnnMultiBound",
        "DnnDataClassPropertyKt",
    ] {
        common::byte_diff_against_kotlinc_cp(
            "DnnDataClassProperty",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("the reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc:\n{diff}"));
    }
}
