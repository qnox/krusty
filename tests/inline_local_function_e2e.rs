//! A function declared inside an `inline` body is `NOT_YET_SUPPORTED_IN_INLINE`, reported at its
//! `fun` keyword. The complete report is compared with kotlinc.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn a_local_function_in_an_inline_function_is_rejected() {
    assert_matches_kotlinc(
        "inline fun a() {\n\
         \x20   fun local() {}\n\
         \x20   local()\n\
         }\n\
         inline fun b() = run {\n\
         \x20   fun inLambda(x: Int) = x\n\
         \x20   inLambda(1)\n\
         }\n\
         inline fun c() {\n\
         \x20   fun String.ext() {}\n\
         }\n\
         class K { inline fun m() { fun q() {} } }\n",
    );
}

#[test]
fn a_local_function_in_an_inline_accessor_is_rejected() {
    assert_matches_kotlinc(
        "inline val d: Int\n\
         \x20   get() {\n\
         \x20       fun g() = 1\n\
         \x20       return g()\n\
         \x20   }\n\
         inline var s: Int\n\
         \x20   get() = 0\n\
         \x20   set(v) {\n\
         \x20       fun h() {}\n\
         \x20       h()\n\
         \x20   }\n",
    );
}

#[test]
fn a_local_function_outside_an_inline_body_is_accepted() {
    let answer = common::expect_box_run_with_stdlib(
        "fun a(): Int {\n\
         \x20   fun local() = 1\n\
         \x20   return local()\n\
         }\n\
         inline fun b(f: () -> Int) = f()\n\
         fun box(): String = if (b { a() } == 1) \"OK\" else \"fail\"\n",
        "InlineLocalFunctionAccepted",
    );
    assert_eq!(answer, "OK");
}

#[test]
fn a_local_function_in_an_anonymous_object_of_an_inline_function_is_accepted() {
    let answer = common::expect_box_run_with_stdlib(
        "inline fun build(): String = object {\n\
         \x20   fun read(): String {\n\
         \x20       fun local() = \"OK\"\n\
         \x20       return local()\n\
         \x20   }\n\
         }.read()\n\
         fun box(): String = build()\n",
        "InlineAnonymousLocalFunction",
    );
    assert_eq!(answer, "OK");
}

#[test]
fn a_local_class_in_an_inline_function_is_rejected_with_its_member_functions() {
    assert_matches_kotlinc(
        "inline fun a() {\n\
         \x20   class L { fun m() {} }\n\
         \x20   abstract class B { fun n() {} ; fun o() {} }\n\
         \x20   val anonymous = object { fun p() {} }\n\
         }\n\
         inline fun b() { interface I { fun q() } }\n\
         inline fun d() { run { class L2 { inner class M { fun k() {} } } } }\n",
    );
}

#[test]
fn a_local_data_class_in_an_inline_function_reports_its_synthesized_functions() {
    assert_matches_kotlinc(
        "inline fun a() {\n\
         \x20   data class D(val x: Int, val y: String)\n\
         \x20   data class E(val x: Int) { fun m() {} }\n\
         }\n",
    );
}

#[test]
fn a_local_enum_class_in_an_inline_function_is_rejected() {
    assert_matches_kotlinc(
        "inline fun b() {\n\
         \x20   enum class En { X, Y; fun m() {} }\n\
         }\n",
    );
}

#[test]
fn a_local_annotation_class_in_an_inline_function_is_rejected() {
    assert_matches_kotlinc(
        "inline fun c() {\n\
         \x20   annotation class An(val v: Int)\n\
         }\n",
    );
}
