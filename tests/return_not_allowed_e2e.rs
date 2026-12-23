//! A `return` that would leave a frame it may not carries kotlinc's `RETURN_NOT_ALLOWED` name at
//! kotlinc's position: from a lambda that is not inlined into its caller, to the named function
//! from an anonymous function, and from an initializer block.

use super::common;

#[test]
fn a_return_from_a_non_inlined_lambda_is_not_allowed() {
    common::assert_error_names_match_kotlinc(
        "fun run(block: () -> Unit) = block()\n\
         fun test() {\n\
         \x20   run { return }\n\
         \x20   run lambda@{ return@lambda }\n\
         }\n\
         fun named(): Int {\n\
         \x20   val f = fun(): Int { return@named 1 }\n\
         \x20   return f()\n\
         }\n",
    );
}

#[test]
fn a_return_in_an_initializer_is_not_allowed() {
    common::assert_error_names_match_kotlinc(
        "class A {\n\
         \x20   init { return }\n\
         }\n",
    );
}
