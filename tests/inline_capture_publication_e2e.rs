//! An inline function's anonymous object can capture a `crossinline` parameter whose type does not
//! resolve. Publishing that capture fails the declaration. The unresolved type is still reported,
//! in the reference compiler's order.

use super::common;

const SOURCE: &str = "\
inline fun f(crossinline task: (indicator: Box) -> Unit) {
    object {
        fun go(indicator: Box) { task(indicator) }
    }
}
";

#[test]
fn an_unpublishable_inline_capture_reports_every_diagnostic() {
    let mut diagnostics = krusty::diag::DiagSink::new();
    let (_file, _symbols, _info) =
        krusty::frontend::analyze_source_standalone(SOURCE, &mut diagnostics);
    let rendered = diagnostics.render("InlineCapture.kt", SOURCE);
    let (_code, reference_stderr) =
        common::reference_compiler_run(&[("InlineCapture.kt", SOURCE)], &[]);
    let krusty_errors = common::compiler_errors(&rendered);
    let reference_errors = common::compiler_errors(&reference_stderr);
    assert_eq!(
        krusty_errors.len(),
        reference_errors.len(),
        "diagnostic count differs from kotlinc.\nkrusty:\n{rendered}\nkotlinc:\n{reference_stderr}"
    );
    assert_eq!(
        krusty_errors, reference_errors,
        "diagnostics differ from kotlinc.\nkrusty:\n{rendered}\nkotlinc:\n{reference_stderr}"
    );
}
