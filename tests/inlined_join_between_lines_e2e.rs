//! An inlined function's `when` join sits between two line rows of one offset: the caller's
//! restored line after the arm's lambda, and the `return`'s own line. kotlinc's redundant-jump
//! pass stops at a line row, so an arm that jumps to that join lands on the `nop` the return
//! leaves, and the jump is not threaded past it.
//!
//! PLATFORM-SPECIFIC: the bytes are the JVM's.
use super::common;

#[test]
fn a_jump_to_a_join_between_line_rows_keeps_kotlincs_nop_target() {
    let src = "package fixture\n\
               \n\
               class Cell(private var item: Any?) {\n\
               \x20   private inline fun <R> take(onElement: (Any) -> R, onEmpty: () -> R): R {\n\
               \x20       while (true) {\n\
               \x20           val current = item\n\
               \x20           return when {\n\
               \x20               current == \"r\" -> {\n\
               \x20                   item = null\n\
               \x20                   continue\n\
               \x20               }\n\
               \x20               current == null -> onEmpty()\n\
               \x20               else -> onElement(current)\n\
               \x20           }\n\
               \x20       }\n\
               \x20   }\n\
               \n\
               \x20   fun tryTake(): String = take({ element -> \"a\" + element }, { \"b\" })\n\
               }\n";
    common::byte_diff_against_kotlinc_cp(
        "InlinedJoinBetweenLines",
        src,
        "fixture/Cell",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .expect("fixture/Cell byte-identical to kotlinc");
}
