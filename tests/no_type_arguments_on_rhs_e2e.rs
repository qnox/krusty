//! A bare generic type on the right of `is` or `as` takes its arguments from the operand, and
//! `NO_TYPE_ARGUMENTS_ON_RHS` reports where the operand does not give them. A bare alias denotes
//! the classifier it expands to, which it must apply to distinct alias parameters or stars. Every
//! program goes through kotlinc and the complete reports are compared, names included.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn a_bare_class_the_operand_does_not_determine_is_named() {
    assert_matches_kotlinc(
        "fun any(x: Any) = x is List\n\
         fun cast(x: Any) = x as List\n\
         fun safe(x: Any?) = x as? Map\n\
         fun unrelated(x: List<Int>) = x is Map\n\
         fun determined(x: Collection<Int>): Boolean = x is List\n\
         fun invariant(x: Map<Any, Any>) = x is MutableMap\n",
    );
}

#[test]
fn a_bare_alias_must_apply_its_class_to_distinct_parameters_or_stars() {
    assert_matches_kotlinc(
        "typealias L<T> = List<T>\n\
         typealias NL<T> = List<T>?\n\
         typealias LStar<T> = List<*>\n\
         typealias MyList<T, X> = List<X>\n\
         typealias MMTT<T> = MutableMap<T, T>\n\
         typealias Dictionary<T> = MutableMap<String, T>\n\
         typealias WriteableMap<K, V> = MutableMap<in K, V>\n\
         typealias ReadableList<T> = MutableList<out T>\n\
         \n\
         fun testL1(x: Collection<Any>) = x is L\n\
         fun testL2(x: Collection<Int>): List<Int> = x as L\n\
         fun testL3(x: Collection<Int>?): List<Int>? = x as L?\n\
         fun testL4(x: Collection<Int>?): List<Int>? = x as? L\n\
         fun testNL1(x: Collection<Int>?): Boolean = x is NL\n\
         fun testNL2(x: Collection<Int>?): List<Int>? = x as NL\n\
         fun testLStar(x: Collection<Int>): List<Int> = x as LStar\n\
         fun testMyList(x: Collection<Int>): List<Int> = x as MyList\n\
         fun testWrong1(x: Map<Any, Any>) = x is MMTT\n\
         fun testWrong2(x: Map<Any, Any>) = x is Dictionary\n\
         fun testWrong3(x: Map<Any, Any>) = x is WriteableMap\n\
         fun testWrong4(x: List<Any>) = x is ReadableList\n\
         fun testWrongCast(x: Map<Any, Any>) {\n\
         \x20   x as MMTT\n\
         }\n",
    );
}
