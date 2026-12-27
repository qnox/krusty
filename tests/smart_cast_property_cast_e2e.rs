//! A written cast reads a smart-cast property at its declared type: kotlinc materializes a smart
//! cast only where a consumer requires the narrowed type, and a cast operand requires none. So the
//! cast keeps its own null check and class check instead of unboxing the narrowed value first.

use super::common;

const SOURCE: &str = r#"
open class B
class C : B()
class P(val arg: Any, val n: Int?)

fun wider(a: P): Number { if (a.arg is Int) return a.arg as Number; return 0 }
fun nullableTarget(a: P): Int? { if (a.arg is Int) return a.arg as Int?; return 0 }
fun safe(a: P): Int? { if (a.arg is Int) return a.arg as? Int; return 0 }
fun same(a: P): C { if (a.arg is C) return a.arg as C; return C() }
fun supertype(a: P): B { if (a.arg is C) return a.arg as B; return B() }
fun nonNull(a: P): Int { if (a.n != null) return a.n as Int; return 0 }
fun repeated(a: P): Int { val x = a.arg as Int; return a.arg as Int }
fun added(a: P): Int { var s = 0; s += a.arg as Int; return s }
fun summed(a: P): Int { var s = 0; s = s + (a.arg as Int); return s }
"#;

#[test]
fn written_casts_over_smart_cast_properties_match_kotlinc() {
    common::byte_diff_against_kotlinc_cp(
        "SmartCastPropertyCast",
        SOURCE,
        "SmartCastPropertyCastKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("SmartCastPropertyCastKt differs from kotlinc: {diff}"));
}
