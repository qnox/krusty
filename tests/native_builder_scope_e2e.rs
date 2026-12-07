//! `buildString { … }` and `buildList { … }` in the native backend.
//!
//! Both are `inline`, so a provider holding their bodies splices them and nothing reaches a
//! backend. A klib publishes no body to splice and the call arrives whole — the same shape the
//! scope functions arrive in, with one difference: the subject the block fills is made by the
//! call rather than written by the caller.
//!
//! `buildString` answers the builder's `toString()`, which is a COPY. That is observable: a
//! program holding the builder through a capture and appending after the call would otherwise see
//! the answer change under it.
//!
//! Every expectation is kotlinc's, taken by running the same program under it.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

/// The text builder, with and without the capacity hint, and the copy the answer is.
#[test]
fn build_string_answers_a_copy_of_what_the_block_appended() {
    let source = "fun box(): String {\n\
         \x20   val plain = buildString {\n\
         \x20       append(\"a\")\n\
         \x20       append(1)\n\
         \x20       append('c')\n\
         \x20   }\n\
         \x20   if (plain != \"a1c\") return \"fail plain: \" + plain\n\
         \x20   val sized = buildString(16) { append(\"sized\") }\n\
         \x20   if (sized != \"sized\") return \"fail sized: \" + sized\n\
         \x20   if (buildString { } != \"\") return \"fail empty\"\n\
         \x20   // The answer is a copy: appending afterwards leaves it as it was.\n\
         \x20   var kept: StringBuilder? = null\n\
         \x20   val taken = buildString { kept = this; append(\"x\") }\n\
         \x20   kept!!.append(\"y\")\n\
         \x20   if (taken != \"x\") return \"fail copy: \" + taken\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "BuildStringScope");
    expect_native_box(source, "BuildStringScope", "OK");
}

/// The list builder. The block fills the subject in place, and what the call answers is that same
/// list — the read-only type it is declared with is a static claim, not a runtime one.
#[test]
fn build_list_answers_the_list_the_block_filled() {
    let source = "fun box(): String {\n\
         \x20   val xs = buildList {\n\
         \x20       add(\"a\")\n\
         \x20       add(\"b\")\n\
         \x20       add(\"c\")\n\
         \x20   }\n\
         \x20   if (xs.size != 3) return \"fail size: \" + xs.size\n\
         \x20   if (xs[0] != \"a\" || xs[2] != \"c\") return \"fail elements: \" + xs\n\
         \x20   val sized = buildList(4) { add(1); add(2) }\n\
         \x20   if (sized.size != 2 || sized[1] != 2) return \"fail sized: \" + sized\n\
         \x20   if (buildList<Int> { }.size != 0) return \"fail empty\"\n\
         \x20   var total = 0\n\
         \x20   for (x in xs) total += x.length\n\
         \x20   if (total != 3) return \"fail iterated: \" + total\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "BuildListScope");
    expect_native_box(source, "BuildListScope", "OK");
}

/// The block is an ordinary closure: it captures, and it runs exactly once, when the subject
/// already exists and before the answer is taken.
#[test]
fn a_builder_block_captures_and_runs_once_over_the_subject() {
    let source = "fun box(): String {\n\
         \x20   var runs = 0\n\
         \x20   val prefix = \"p\"\n\
         \x20   val text = buildString {\n\
         \x20       runs++\n\
         \x20       append(prefix)\n\
         \x20       append(runs)\n\
         \x20   }\n\
         \x20   if (runs != 1) return \"fail runs: \" + runs\n\
         \x20   if (text != \"p1\") return \"fail text: \" + text\n\
         \x20   val nested = buildString { append(buildString { append(\"in\") }) }\n\
         \x20   if (nested != \"in\") return \"fail nested: \" + nested\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "BuilderBlockCaptures");
    expect_native_box(source, "BuilderBlockCaptures", "OK");
}

/// The set and map builders. Kotlin declares `buildSet` and `buildMap` over the stdlib's own
/// `HashSet`/`HashMap`, whose `build()` ends the block and answers the builder itself.
#[test]
fn build_set_and_build_map_answer_what_the_block_filled() {
    let source = "fun box(): String {\n\
         \x20   val set = buildSet {\n\
         \x20       add(\"a\")\n\
         \x20       add(\"b\")\n\
         \x20       add(\"a\")\n\
         \x20   }\n\
         \x20   if (set.size != 2 || !set.contains(\"a\") || !set.contains(\"b\")) return \"fail set: \" + set\n\
         \x20   val sized = buildSet(4) { add(1); add(2) }\n\
         \x20   if (sized.size != 2 || !sized.contains(2)) return \"fail sized: \" + sized\n\
         \x20   if (buildSet<Int> { }.size != 0) return \"fail empty set\"\n\
         \x20   val map = buildMap {\n\
         \x20       put(\"a\", 1)\n\
         \x20       put(\"b\", 2)\n\
         \x20       put(\"a\", 3)\n\
         \x20   }\n\
         \x20   if (map.size != 2 || map[\"a\"] != 3 || map[\"b\"] != 2) return \"fail map: \" + map\n\
         \x20   if (buildMap<String, Int> { }.size != 0) return \"fail empty map\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "BuildSetAndMapScope");
    expect_native_box(source, "BuildSetAndMapScope", "OK");
}
