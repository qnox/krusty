//! `receiver.f(args)` where `f` is a VALUE of extension function type is `f.invoke(receiver, args)`.
//!
//! kotlinc places that invoke at the scope-tower level of the value, not of the receiver:
//! - with an expression receiver, members of the receiver win, then the local level (local
//!   extension functions and extension-function-typed locals/parameters, nearest first), then
//!   implicit receivers (member extensions, then their extension-function-typed properties), then
//!   top-level extension functions, then top-level properties;
//! - with an object or companion named by its classifier (`TheScope.f()`), the singleton's own
//!   members and extensions form the last tower group, so any applicable function value beats
//!   even a member of that object.
//!
//! Every fixture runs under both compilers and must produce kotlinc's `OK`.

use super::common;

#[test]
fn suspend_extension_function_parameter_on_object_qualifier_is_accepted_like_kotlinc() {
    common::assert_accepted_like_kotlinc(
        "interface Scope\n\
         object TheScope : Scope\n\
         suspend fun <R> scope(block: suspend Scope.() -> R): R = TheScope.block()\n",
    );
}
