//! A folded null check keeps the end of a scope that stands in front of the jump's target label in
//! front of the `pop` too.
//!
//! `toData(event)?.let { return it }` is a safe call whose inline body leaves the function. kotlinc
//! folds `astore; aload; ifnull` into `dup; ifnull L`, puts the `pop` after `L`, and ends the
//! inlined lambda's locals (`it`, `$i$a$-let…`) at the label in front of `L`, so their range stops
//! at the `areturn`. krusty moved those ends after the `pop`.
use super::common;

const SOURCE: &str = "import kotlin.coroutines.Continuation\n\
    \n\
    class ClosedException : Exception()\n\
    \n\
    class Source(private val items: List<Int>) {\n\
    \x20   private var next = 0\n\
    \x20   fun receive(): Int {\n\
    \x20       if (next >= items.size) throw ClosedException()\n\
    \x20       return items[next++]\n\
    \x20   }\n\
    }\n\
    \n\
    class Reader(private val source: Source) {\n\
    \x20   fun toData(event: Int): String? = if (event % 2 == 0) \"even$event\" else null\n\
    \n\
    \x20   suspend fun readPart(): String? {\n\
    \x20       try {\n\
    \x20           while (true) {\n\
    \x20               val event = source.receive()\n\
    \x20               toData(event)?.let { return it }\n\
    \x20           }\n\
    \x20       } catch (_: ClosedException) {\n\
    \x20           return null\n\
    \x20       }\n\
    \x20   }\n\
    }\n";

#[test]
fn an_inline_scope_ending_before_a_folded_null_check_target_matches_kotlinc() {
    common::assert_class_code_matches_kotlinc("NullCheckFoldScopeEnd", SOURCE, "Reader");
}
