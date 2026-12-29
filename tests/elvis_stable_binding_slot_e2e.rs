//! kotlinc's `JvmOptimizationLowering` removes the temporary an elvis declares for a read of an
//! immutable binding, so an inline call on the right side numbers its locals as if there were none.

use super::common;

const ELVIS_OVER_PARAMETER: &str = "\
fun a(f: ((Int) -> Int)?) {\n\
    val y = f ?: run { { it + 1 } }\n\
    println(y(1))\n\
}\n\
\n\
fun b(s: String?, n: String): Int {\n\
    val x = s ?: n\n\
    return x.length\n\
}\n\
\n\
fun c(s: String?): Int {\n\
    var v = s\n\
    val x = v ?: \"d\"\n\
    v = null\n\
    return x.length\n\
}\n\
";

#[test]
fn an_elvis_over_an_immutable_binding_holds_no_temporary_slot() {
    common::assert_class_code_matches_kotlinc(
        "ElvisStableBinding",
        ELVIS_OVER_PARAMETER,
        "ElvisStableBindingKt",
    );
}
