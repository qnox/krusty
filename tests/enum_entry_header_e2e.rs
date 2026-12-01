//! An inline function's anonymous object can capture a `crossinline` parameter whose type does not
//! resolve. Publishing that capture used to stop signature publication, so a later enum-entry
//! method had no callable header and checking it panicked.

use super::common;

const SOURCE: &str = "\
private inline fun <T> compute(crossinline action: (Missing) -> T): T =
    object {
        fun compute(value: Missing): T = action(value)
    }.compute(null!!)

enum class Mode {
    WORD {
        override fun find(boundary: String): String = boundary
    };
    abstract fun find(boundary: String): String
}
";

#[test]
fn an_unresolved_capture_does_not_drop_an_enum_entry_method_header() {
    let mut diagnostics = krusty::diag::DiagSink::new();
    let (_file, _symbols, _info) =
        krusty::frontend::analyze_source_standalone(SOURCE, &mut diagnostics);
    let rendered = diagnostics.render("EnumEntryHeader.kt", SOURCE);
    assert!(
        !rendered.contains("panicked"),
        "krusty panicked:\n{rendered}"
    );
    let result = common::compiler_diagnostics(&[("EnumEntryHeader.kt", SOURCE)], &[]);
    common::expect_identical_rejection(&result, "unresolved capture with an enum entry");
}
