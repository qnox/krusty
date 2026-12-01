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
    let result = common::compiler_diagnostics(&[("InlineCapture.kt", SOURCE)], &[]);
    common::expect_identical_rejection(&result, "unpublishable inline capture");
}
