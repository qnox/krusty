//! A lambda in a local class's initializer reads an outer class's property through the receiver
//! the constructor takes, not as a captured value.

use super::common;

#[test]
fn an_initializer_lambda_of_a_local_class_reads_an_outer_property() {
    common::expect_box_ok_with_stdlib(
        "class Outer(val q: Int) {\n\
         \x20   inner class Inner {\n\
         \x20       fun nested(): Int {\n\
         \x20           class L {\n\
         \x20               val f = { q }\n\
         \x20               val g = { { q } }\n\
         \x20           }\n\
         \x20           return L().f() + L().g()()\n\
         \x20       }\n\
         \x20   }\n\
         }\n\
         fun box(): String = if (Outer(4).Inner().nested() == 8) \"OK\" else \"fail\"\n",
        "local_class_outer_property_capture",
    );
}
