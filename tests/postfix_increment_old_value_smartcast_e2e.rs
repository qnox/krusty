//! The result of a postfix `++` is the old value of the variable, so it keeps the type the read
//! proved even where `inc` was selected on the wider declared type.

use super::common;
use super::diagnostics_parity_support::expected_unsafe_call;

fn diags(src: &str) -> Vec<String> {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    common::front_end_diagnostics(src, &[stdlib], Some(jdk.as_path()))
}

#[test]
fn postfix_increment_result_keeps_the_proven_type_of_the_old_value() {
    const SRC: &str = "class MyClass { fun hi() = 1 }\n\
operator fun MyClass?.inc(): MyClass? = null\n\
fun test(): Int {\n\
    var i: MyClass?\n\
    i = MyClass()\n\
    val j = i++\n\
    return j.hi()\n\
}\n";
    assert_eq!(diags(SRC), Vec::<String>::new());
}

#[test]
fn postfix_increment_result_of_an_unproven_variable_stays_nullable() {
    const SRC: &str = "class MyClass { fun hi() = 1 }\n\
operator fun MyClass?.inc(): MyClass? = null\n\
fun test(i0: MyClass?): Int {\n\
    var i: MyClass? = i0\n\
    val j = i++\n\
    return j.hi()\n\
}\n";
    assert_eq!(diags(SRC), vec![expected_unsafe_call("MyClass?")]);
}
