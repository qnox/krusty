//! A Java interface's static methods are not inherited: an implementing class's body does not
//! reach them unqualified, while a class's statics belong to every subclass's static scope.

use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

const FACET: &str = "public interface Facet {\n\
                     \x20   static String marker() { return \"OK\"; }\n\
                     }\n";

#[test]
fn an_implementing_class_does_not_inherit_a_java_interface_static() {
    const IMPL: &str = "class Impl : Facet {\n\
                        \x20   fun direct(): String = Facet.marker()\n\
                        \x20   fun read(): String = marker()\n\
                        }\n";
    let result = common::compiler_diagnostics(&[("Facet.java", FACET), ("Impl.kt", IMPL)], &[]);
    let expected = vec![ObservedError {
        file: "Impl.kt".to_string(),
        line: 3,
        column: 26,
        message: "unresolved reference 'marker'.".to_string(),
    }];
    assert_eq!(
        errors(&result.reference_stderr),
        expected,
        "kotlinc's diagnostics"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty_errors, expected, "krusty's diagnostics");
}

#[test]
fn a_java_interface_static_stays_callable_through_the_interface() {
    const IMPL: &str = "class Impl : Facet {\n\
                        \x20   fun direct(): String = Facet.marker()\n\
                        }\n";
    let result = common::compiler_diagnostics(&[("Facet.java", FACET), ("Impl.kt", IMPL)], &[]);
    assert_eq!(
        errors(&result.reference_stderr),
        Vec::new(),
        "kotlinc's diagnostics"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty_errors, Vec::new(), "krusty's diagnostics");
    assert_eq!(result.krusty_code, 0, "krusty rejected the qualified call");
}
