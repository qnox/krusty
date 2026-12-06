//! A when guard on `val parent = anchor?.parent` reads `anchor.prev` as a non-null
//! receiver. kotlinc 2.4.21 accepts that program and reports no diagnostics.

use super::common;

#[test]
fn a_when_guard_smart_casts_the_safe_call_receiver() {
    let source = include_str!("box_regressions/whenGuardPrevSibling.kt");
    let result = common::compiler_diagnostics(
        &[("whenGuardPrevSibling.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}\n--- kotlinc ---\n{}",
        result.reference_stderr
    );
    assert_eq!(krusty_errors.len(), 0);
    assert_eq!(kotlinc_errors.len(), 0);
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box(
            source,
            "whenGuardPrevSibling",
            &[common::stdlib_jar()],
            Some(jdk.as_path()),
        ),
        Some("OK".to_string())
    );
}
