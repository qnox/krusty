use super::common;

/// A class whose supertype is a typealias to a function type implements that function type: its
/// `invoke` overrides the function classifier's, with the arguments the alias expands to.
#[test]
fn a_class_implements_a_function_type_through_a_typealias() {
    let source = include_str!("box_regressions/typealiasFunctionTypeSupertype.kt");
    common::expect_box_same_as_kotlinc(source, "typealias_function_type_supertype");
}

const REJECTED: &str = "typealias Handler<X, Y> = (x: X) -> Y\n\
\n\
abstract class Base<X, Y> : Handler<X, Y>\n\
\n\
class Impl : Base<Any, Any>()\n\
\n\
typealias Receiver = String.() -> Int\n\
\n\
abstract class Extension : Receiver\n\
\n\
class Direct : String.(Int) -> Unit {\n\
    override fun invoke(p1: String, p2: Int) {}\n\
}\n\
\n\
abstract class Contextual : context(String) () -> Int\n";

/// A concrete subclass of an abstract class that inherits `invoke` through an alias leaves it
/// unimplemented, and an extension or context function type is not a supertype, written directly
/// or through an alias.
#[test]
fn function_type_supertypes_are_checked_like_kotlinc() {
    let result =
        common::compiler_diagnostics(&[("Rejected.kt", REJECTED)], &[common::stdlib_jar()]);
    let reference = common::compiler_errors(&result.reference_stderr);
    assert_eq!(common::compiler_errors(&result.krusty_stdout), []);
    assert_eq!(common::compiler_errors(&result.krusty_stderr), reference);
    let positions = reference
        .iter()
        .map(|error| (error.line, error.column))
        .collect::<Vec<_>>();
    assert_eq!(positions, [(5, 1), (9, 28), (11, 16), (15, 29)]);
}
