//! A declaration named with underscores only and without back-ticks is `UNDERSCORE_IS_RESERVED`:
//! a type parameter, and a function, constructor or primary-constructor parameter, as well as the
//! classifiers, functions and properties named `_`. A lambda, anonymous function, setter, `catch`,
//! `for` or destructuring `_` is an unused binding and is not reported. The complete reports are
//! compared with kotlinc's, names included.

use super::common;

#[test]
fn a_reserved_declaration_name_is_reported_where_kotlinc_reports_it() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "class A(_: Int, val __: Int) { constructor(_: String) : this(1, 2) }\n\
             fun <_> typeParameter() {}\n\
             class B<_>\n\
             interface C<__> { fun <___> member(_: Int) }\n\
             typealias Alias<_> = List<Int>\n\
             fun parameters(_: Int, __: Int) {}\n\
             val anonymous = fun(_: Int) {}\n\
             val functionType: (_: Int) -> Unit = {}\n\
             val lambda = { _: Int -> }\n\
             fun unused() {\n\
             \x20   try {} catch (_: Exception) {}\n\
             \x20   for (_ in 1..2) {}\n\
             \x20   val (_, second) = 1 to 2\n\
             }\n\
             var setter: Int = 0\n\
             \x20   set(_) {}\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}
