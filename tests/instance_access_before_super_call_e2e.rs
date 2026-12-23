//! A constructor header cannot read the instance under construction: `this`, or a member of it
//! reached implicitly, before the supertype constructor has run. Both forms carry kotlinc's
//! `INSTANCE_ACCESS_BEFORE_SUPER_CALL` name at kotlinc's position.

use super::common;

#[test]
fn a_member_read_in_a_super_call_argument_is_an_instance_access_before_the_super_call() {
    common::assert_error_names_match_kotlinc(
        "open class Base(x: Any)\n\
         class A : Base {\n\
         \x20   val property = 1\n\
         \x20   constructor() : super(property)\n\
         \x20   constructor(a: Int) : super(property + a)\n\
         }\n",
    );
}

#[test]
fn this_in_a_super_call_argument_is_an_instance_access_before_the_super_call() {
    common::assert_error_names_match_kotlinc(
        "open class Base(x: Any)\n\
         class A : Base {\n\
         \x20   constructor() : super(this)\n\
         \x20   constructor(a: Int) : super(this.hashCode())\n\
         }\n",
    );
}
