//! Exiting `while (e != null && e !is Header)` leaves the variable as `Header?`.
//! kotlinc 2.4.21 accepts that program and reports no diagnostics.

use super::common;

#[test]
fn a_while_negated_type_check_smart_casts_the_value_that_exits() {
    let source = include_str!("box_regressions/whileNegatedTypeCheckSmartCast.kt");
    let result = common::compiler_diagnostics(
        &[("whileNegatedTypeCheckSmartCast.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}"
    );
    assert_eq!(krusty_errors.len(), 0);
    assert_eq!(kotlinc_errors.len(), 0);
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box(
            source,
            "whileNegatedTypeCheckSmartCast",
            &[common::stdlib_jar()],
            Some(jdk.as_path()),
        ),
        Some("OK".to_string())
    );
}
