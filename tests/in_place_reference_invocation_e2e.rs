//! A function reference invoked where it is written is the call it adapts.
//!
//! kotlinc expands `(::f)(x)` as it expands an immediately invoked lambda: no reference class, no
//! `Function` object, and the operands are the call's own arguments. Receiver-bound, unbound,
//! constructor and defaulted references take the same expansion, so `box` holds only the calls. A
//! property reference is a `KProperty` object and keeps its class.

use super::common;

const SOURCE: &str = "\
class C(val v: Int) {
    fun m(x: Int) = x + v
}
fun g(x: Int) = x
fun d(x: Int = 1) = x
fun u(x: Int) {}
fun s(vararg xs: Int) = xs.sum()
fun box(): String {
    val c = C(1)
    var r = 0
    r += (::g)(1)
    r += (c::m)(2)
    r += (C::m)(c, 2)
    r += (::d)(3)
    r += (::C)(4).v
    r += (::s)(intArrayOf(1, 2))
    (::u)(1)
    return if (r == 0) \"fail\" else \"OK\"
}
";

#[test]
fn a_function_reference_invoked_in_place_is_its_call() {
    common::assert_classes_identical_to_kotlinc(
        "InPlaceReference",
        SOURCE,
        &["InPlaceReferenceKt"],
    );
}
