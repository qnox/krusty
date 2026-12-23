//! kotlinc's `TemporaryVariablesEliminationTransformer` ends with `removeUnusedLocalVariables`, so
//! the slots an inlined body keeps are numbered without the gaps its folded temporaries left.
//!
//! The splice hands the lambda's locals the next raw index after the body's own, and a body local
//! and a lambda local with the same raw index share a final slot. `firstNotNullOfOrNull` folds the
//! element temporary away; with the gap left in place the lambda parameter landed one raw index
//! higher and no longer shared its slot with the body's `result`.
use super::common;

const SOURCE: &str =
    "fun first(l: List<String>): String? = l.firstNotNullOfOrNull { it.ifEmpty { null } }\n\
    \n\
    fun lengths(l: List<String>): String? = l.firstNotNullOfOrNull { s -> s.length.toString() }\n\
    \n\
    fun nested(m: List<List<String>>): String? =\n\
    \x20   m.firstNotNullOfOrNull { x -> x.firstNotNullOfOrNull { it.ifEmpty { null } } }\n\
    \n\
    fun folded(r: Result<String>): String = r.fold({ it }, { e -> e.message ?: \"x\" })\n";

#[test]
fn an_inlined_body_numbers_its_slots_after_its_folded_temporaries_are_removed() {
    common::assert_class_code_matches_kotlinc(
        "InlineCalleeSlotCompaction",
        SOURCE,
        "InlineCalleeSlotCompactionKt",
    );
}
