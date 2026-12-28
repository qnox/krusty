//! A member-extension property or function of a compiled dependency, called inside a context
//! scope, loads its dispatch receiver, context argument and extension receiver in parameter order
//! without temporaries, as kotlinc does.

use super::common;

const LIBRARY: &str = "abstract class Base<T> {\n\
    \x20   context(_: T)\n\
    \x20   abstract val String.foo: Int?\n\
    \n\
    \x20   context(_: T)\n\
    \x20   abstract var String.bar: Int\n\
    \n\
    \x20   context(_: T)\n\
    \x20   abstract fun String.baz(): Int\n\
    }\n";

const MAIN: &str = "context(_: String)\n\
    fun Base<String>.readFoo(s: String): Int? = s.foo\n\
    \n\
    context(_: String)\n\
    fun Base<String>.writeBar(s: String, next: Int) {\n\
    \x20   s.bar = next\n\
    }\n\
    \n\
    context(_: String)\n\
    fun Base<String>.callBaz(s: String): Int = s.baz()\n";

#[test]
fn a_dependency_member_extension_loads_its_operands_in_parameter_order() {
    let library = common::kotlinc_library(LIBRARY).expect("reference kotlinc is provisioned");
    let args = common::language_directives::kotlinc_args(MAIN);
    let comparison = common::compare_with_kotlinc_plugin(
        "ExternalMemberExtensionOperands",
        MAIN,
        "ExternalMemberExtensionOperandsKt",
        &[common::stdlib_jar(), library],
        "25",
        &args,
    )
    .expect("reference kotlinc is provisioned");
    assert_eq!(
        comparison.krusty_bytes, comparison.reference_bytes,
        "bytecode differs from kotlinc:\n--- krusty ---\n{}\n--- kotlinc ---\n{}",
        comparison.krusty, comparison.reference
    );
}
