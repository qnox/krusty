//! A call that omits defaulted arguments becomes the `$default` stub's call, a composite expression
//! kotlinc cannot name in the platform value check. It keeps the callee's erased result in a
//! temporary, checks that with the message-less `checkNotNull`, and casts the value read back.

use super::common;

#[test]
fn a_call_omitting_defaults_checks_its_erased_result_before_the_cast_like_kotlinc() {
    const SRC: &str = r#"fun <T> withContext(context: Any? = null, f: () -> T): T = f()
fun <T> run4(f: () -> T): T = f()
fun <T> identity(x: T, y: Int = 0): T = x

class Calls {
    fun omittedLambdaDefault(): String = withContext(null) { String::class.java.cast("a") }
    fun omittedFirstDefault(): String = withContext { String::class.java.cast("a") }
    fun noDefaults(): String = run4 { String::class.java.cast("a") }
    fun omittedTrailingDefault(): String = identity(String::class.java.cast("a"))
    fun suppliedTrailingDefault(): String = identity(String::class.java.cast("a"), 1)
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("DefaultCallUnnamedCheck.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
