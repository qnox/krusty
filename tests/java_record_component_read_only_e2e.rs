//! A Java record component's accessor `name()` declares a read-only synthetic property, however
//! the record's other methods are spelled: kotlinc rejects an assignment even when the record
//! declares a method that looks like the property's setter.

use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

#[test]
fn a_component_property_beside_a_setter_spelled_method_stays_read_only() {
    let java = (
        "R.java",
        "public record R(String Name) {\n    public void setName(String value) {}\n}\n",
    );
    let kotlin = (
        "Main.kt",
        "fun box(r: R): String {\n    r.Name = \"changed\"\n    return r.Name\n}\n",
    );
    let result = common::compiler_diagnostics_with_shared_args(
        &[java, kotlin],
        &[],
        &["-jvm-target".to_string(), "17".to_string()],
    );
    let expected = vec![ObservedError {
        file: "Main.kt".to_string(),
        line: 2,
        column: 7,
        message: "'val' cannot be reassigned.".to_string(),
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
