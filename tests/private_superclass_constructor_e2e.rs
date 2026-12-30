//! A superclass constructor the subclass cannot see is reported at the call that names it, in a
//! class header and in a secondary constructor's `super(...)`. The complete reports are compared
//! with kotlinc.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn a_private_constructor_is_reported_at_a_class_header_call() {
    assert_matches_kotlinc(
        "open class B { private constructor() }\n\
         class C : B()\n\
         open class B2 private constructor(x: Int)\n\
         class C2 : B2(1)\n",
    );
}

#[test]
fn a_private_constructor_is_reported_at_a_secondary_super_call() {
    assert_matches_kotlinc(
        "open class B5 { private constructor(); constructor(x: Int) }\n\
         class C5 : B5 { constructor() : super() }\n\
         class C6 : B5 { constructor() : super(1) }\n",
    );
}

#[test]
fn a_protected_constructor_stays_callable_from_a_subclass() {
    common::expect_box_same_as_kotlinc(
        "open class B3 { protected constructor() ; fun ok() = \"OK\" }\n\
         class C3 : B3()\n\
         class C4 : B3 { constructor() : super() }\n\
         fun box() = C3().ok() + C4().ok().take(0)\n",
        "private_superclass_constructor_protected",
    );
}
