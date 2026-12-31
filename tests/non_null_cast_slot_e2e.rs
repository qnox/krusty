//! kotlinc declares the null-check temporary of a non-null cast (`as T` on a value that may be
//! null) before it evaluates the operand, so a local the operand's own evaluation allocates (the
//! element an inlined `single` binds) sits one slot above it. The temporary folds into a `dup`
//! afterwards; in a suspend lambda a later local reuses its slot, so the gap stays.

use super::common;

const SOURCE: &str = "\
class Reg(val id: String, val svc: Any)\n\
\n\
fun booted(): List<Reg> = listOf(Reg(\"a\", \"x\"))\n\
\n\
class T {\n\
    fun f() = sequence {\n\
        val provider = booted().single { it.id == \"a\" }.svc as String\n\
        val p = listOf(provider)\n\
        yield(1)\n\
        println(p)\n\
    }\n\
}\n\
";

#[test]
fn a_non_null_cast_reserves_its_slot_while_the_operand_is_evaluated() {
    common::assert_class_code_matches_kotlinc("NonNullCastSlot", SOURCE, "T$f$1");
}

/// A cast on a line of its own writes that line between the temporary's store and its first
/// load, which keeps kotlinc from folding the pair into a `dup`.
const MULTI_LINE: &str = "\
class Reg(val id: String, val service: Any)\n\
\n\
fun booted(): List<Reg> = listOf(Reg(\"a\", \"x\"))\n\
\n\
fun f(r: Reg): Int {\n\
    val provider =\n\
        r\n\
            .service as String\n\
    return provider.length\n\
}\n\
";

#[test]
fn a_cast_on_another_line_keeps_its_temporary() {
    common::assert_class_code_matches_kotlinc("NonNullCastLine", MULTI_LINE, "NonNullCastLineKt");
}
