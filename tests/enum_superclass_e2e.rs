//! An enum class extends no class. Its interfaces are not constructed.

use super::common;

#[track_caller]
fn assert_same_errors(name: &str, source: &str) {
    let result = common::compiler_diagnostics(&[(name, source)], &[common::stdlib_jar()]);
    assert_eq!(
        (
            result.krusty_code,
            common::rendered_error_blocks(&result.krusty_stderr, true)
        ),
        (
            result.reference_code,
            common::rendered_error_blocks(&result.reference_stderr, true)
        ),
        "krusty:\n{}\n\nkotlinc:\n{}",
        result.krusty_stderr,
        result.reference_stderr
    );
}

#[test]
fn an_enum_class_cannot_extend_a_class() {
    assert_same_errors(
        "EnumSuperclass.kt",
        "open class O\n\
         class Final\n\
         open class P\n\
         object S\n\
         typealias A = O\n\
         enum class Called : O() { Q }\n\
         enum class Listed : O { Q }\n\
         enum class Aliased : A { Q }\n\
         enum class Top : Any() { Q }\n\
         enum class Sealed : Final() { Q }\n\
         enum class Single : S { Q }\n\
         enum class Two : O(), P() { Q }\n\
         class Holder { enum class Nested(val x: Int) : O() { Q(1) } }\n",
    );
}

#[test]
fn an_enum_class_does_not_construct_an_interface() {
    assert_same_errors(
        "EnumInterfaceCall.kt",
        "interface I\n\
         enum class Called : I() { Q }\n",
    );
}
