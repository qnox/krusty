//! `x is List<*>` — an `is` check against `kotlin.collections.List`.
//!
//! The runtime builds two kinds of list: the immutable one `listOf` answers and the growable one
//! `ArrayList()` answers. A check writes the INTERFACE, which is neither of those types, so both
//! name a marker and the check compares against that.
//!
//! A file that declares a list of its OWN keeps declining. Such a class wears no marker, and
//! answering `false` for an object that is a list would be a wrong answer rather than a refusal.
//!
//! Every expectation is kotlinc's, taken by running the same program under it.

use super::common::{
    expect_box_ok_with_stdlib, expect_native_box, kotlin_native_box, kotlinc_box_result,
};

/// Require kotlinc's answer, krusty's JVM answer and the NATIVE answer to agree.
fn every_backend_agrees_with_kotlinc(stem: &str, source: &str) {
    assert_eq!(
        kotlinc_box_result(source),
        "OK",
        "{stem}: unexpected kotlinc result"
    );
    expect_box_ok_with_stdlib(source, stem);
    expect_native_box(source, stem, "OK");
}

/// The immutable list `listOf` answers.
#[test]
fn a_built_list_is_a_list() {
    let source = "fun box(): String {\n\
         \x20   val x: Any = listOf(1, 2, 3)\n\
         \x20   return if (x is List<*>) \"OK\" else \"fail\"\n\
         }\n";
    every_backend_agrees_with_kotlinc("BuiltListIsList", source);
}

/// The GROWABLE one, which is a different runtime type wearing the same marker.
#[test]
fn a_growable_list_is_a_list_too() {
    let source = "fun box(): String {\n\
         \x20   val x: Any = ArrayList<Int>()\n\
         \x20   return if (x is List<*>) \"OK\" else \"fail\"\n\
         }\n";
    every_backend_agrees_with_kotlinc("GrowableListIsList", source);
}

/// A value that is no list answers false, so the marker is not on everything.
#[test]
fn a_value_that_is_no_list_answers_false() {
    let source = "fun box(): String {\n\
         \x20   val s: Any = \"text\"\n\
         \x20   val n: Any = 1\n\
         \x20   return if (s is List<*> || n is List<*>) \"fail\" else \"OK\"\n\
         }\n";
    every_backend_agrees_with_kotlinc("NonListIsNotList", source);
}

/// Narrowed by the check, the value is usable as a list — which is what the corpus case does.
#[test]
fn a_checked_list_is_walkable_after_the_check() {
    let source = "fun total(x: Any): Int {\n\
         \x20   var sum = 0\n\
         \x20   if (x is List<*>) {\n\
         \x20       for (i in x.indices) sum = sum * 10 + i\n\
         \x20   }\n\
         \x20   return sum\n\
         }\n\
         fun box(): String {\n\
         \x20   val answer = total(listOf(0, 0, 0, 0))\n\
         \x20   return if (answer == 123) \"OK\" else \"fail \" + answer\n\
         }\n";
    every_backend_agrees_with_kotlinc("CheckedListWalks", source);
}

/// Through a TYPEALIAS, which is the other corpus case: the alias is the same type.
#[test]
fn a_list_answers_through_an_alias_of_it() {
    let source = "typealias L<T> = List<T>\n\
         fun box(): String {\n\
         \x20   val test: Collection<Int> = listOf(1, 2, 3)\n\
         \x20   if (test !is L) return \"fail is\"\n\
         \x20   val again = test as L\n\
         \x20   return if (again.size == 3) \"OK\" else \"fail size\"\n\
         }\n";
    every_backend_agrees_with_kotlinc("ListThroughAlias", source);
}

/// A CAST reads the same answer the check does, and fails where the check would answer false.
#[test]
fn a_cast_to_list_fails_on_a_value_that_is_none() {
    let source = "fun box(): String {\n\
         \x20   val s: Any = \"text\"\n\
         \x20   return try {\n\
         \x20       s as List<*>\n\
         \x20       \"fail no throw\"\n\
         \x20   } catch (e: ClassCastException) {\n\
         \x20       \"OK\"\n\
         \x20   }\n\
         }\n";
    every_backend_agrees_with_kotlinc("CastToListFails", source);
}

/// A class of the program's own that implements a collection interface wears the runtime markers
/// of the interfaces it implements, so a check against another collection interface answers
/// `false`, as kotlinc does, rather than declining.
#[test]
fn a_class_of_its_own_collection_is_checked_by_its_markers() {
    let source = "class Own : Iterable<Int> {\n\
         \x20   override fun iterator(): Iterator<Int> = listOf(1).iterator()\n\
         }\n\
         fun box(): String {\n\
         \x20   val x: Any = Own()\n\
         \x20   return if (x is List<*>) \"fail\" else \"OK\"\n\
         }\n";
    every_backend_agrees_with_kotlinc("OwnCollectionMarkers", source);
}

/// `List::class` names the marker, and the marker is named `kotlin.collections.List`.
///
/// The descriptor an `is` compares against is the one a class literal READS A NAME off, so the
/// marker may answer only for the spelling it is named after. It once answered for `ArrayList` and
/// `MutableList` too, and `java.util.ArrayList::class.simpleName` then said `List`.
#[test]
fn the_list_marker_names_the_interface_it_stands_for() {
    let source = "fun box(): String {\n\
         \x20   val k = List::class\n\
         \x20   if (k.simpleName != \"List\") return \"fail simple \" + k.simpleName\n\
         \x20   return \"OK\"\n\
         }\n";
    every_backend_agrees_with_kotlinc("ListMarkerIsNamedList", source);
}

/// A class literal over a list type the marker is NOT named after keeps its own name.
#[test]
fn a_growable_lists_class_literal_keeps_its_own_name() {
    let source = "fun box(): String =\n\
         \x20   if (java.util.ArrayList::class.simpleName == \"ArrayList\") \"OK\"\n\
         \x20   else \"fail \" + java.util.ArrayList::class.simpleName\n";
    assert_eq!(
        kotlinc_box_result(source),
        "OK",
        "GrowableListClassLiteral: unexpected kotlinc result"
    );
    expect_box_ok_with_stdlib(source, "GrowableListClassLiteral");
}

/// A check against a MUTABLE collection interface answers from the mutable marker, which the
/// runtime's growable collections wear and its read-only ones do not.
///
/// PLATFORM-SPECIFIC: Kotlin/Native's `listOf(1, 2, 3)` and `emptyList()` are no `MutableList`,
/// while the JVM's `Arrays.asList` and empty list are `java.util.List`s, which `is MutableList`
/// accepts there. The expectation is therefore kotlinc-native's own answer.
#[test]
fn a_mutable_collection_check_answers_as_kotlin_native_does() {
    let source = "fun box(): String {\n\
         \x20   val built: Any = listOf(1, 2, 3)\n\
         \x20   if (built is MutableList<*>) return \"fail built\"\n\
         \x20   val empty: Any = emptyList<Int>()\n\
         \x20   if (empty is MutableList<*>) return \"fail empty\"\n\
         \x20   val growable: Any = mutableListOf(1)\n\
         \x20   if (growable !is MutableList<*>) return \"fail growable\"\n\
         \x20   if (growable !is MutableCollection<*>) return \"fail collection\"\n\
         \x20   val set: Any = mutableSetOf(1)\n\
         \x20   if (set !is MutableSet<*>) return \"fail set\"\n\
         \x20   val map: Any = mutableMapOf(1 to 2)\n\
         \x20   if (map !is MutableMap<*, *>) return \"fail map\"\n\
         \x20   return \"OK\"\n\
         }\n";
    if let Some(answer) = kotlin_native_box(source) {
        assert_eq!(
            answer, "OK",
            "MutableCollectionCheck: unexpected kotlinc-native result"
        );
    }
    expect_native_box(source, "MutableCollectionCheck", "OK");
}
