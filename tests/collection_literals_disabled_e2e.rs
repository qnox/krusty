//! With the `CollectionLiterals` feature off, `[…]` outside an annotation is an array literal that
//! kotlinc rejects, and reports the missing feature too. Both names are on the literal, beside
//! whatever mismatch its array type has with the expectation. Every program is compared against
//! kotlinc's complete diagnostics, names included.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn a_literal_where_a_collection_is_expected_reports_the_mismatch_and_both_names() {
    assert_matches_kotlinc(
        "class Irrelevant\n\
         fun a(): Irrelevant = [\"1\", \"2\"]\n\
         fun b(): Irrelevant { return [] }\n\
         val c: List<String> = [\"x\"]\n\
         val d: List<Int> = []\n",
    );
}

#[test]
fn a_literal_with_no_expectation_reports_both_names() {
    assert_matches_kotlinc(
        "val a = [1, 2]\n\
         fun b() { val c = [\"y\"]; val d: Any = [\"z\", 1] }\n",
    );
}

#[test]
fn a_literal_where_an_array_is_expected_still_reports_both_names() {
    assert_matches_kotlinc(
        "val a: Array<String> = [\"x\"]\n\
         val b: IntArray = [1, 2]\n\
         fun e(x: Array<String>) {}\n\
         fun f() { e([\"q\"]) }\n",
    );
}

#[test]
fn an_array_literal_inside_an_annotation_is_not_reported() {
    common::expect_box_ok_with_stdlib(
        "annotation class Tags(val values: Array<String>)\n\
         @Tags([\"a\", \"b\"])\n\
         class Tagged\n\
         fun box(): String = \"OK\"\n",
        "AnnotationArrayLiteral",
    );
}
