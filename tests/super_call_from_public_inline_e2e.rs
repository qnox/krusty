//! `super` written in the body of a public-API `inline` function. The body is published into every
//! caller, so kotlinc reports SUPER_CALL_FROM_PUBLIC_INLINE on each `super` qualifier, also through
//! a lambda or an anonymous object that names an outer class. A `super` of a class the body
//! declares itself, an `internal` or `private` inline function, and an enum entry body stay clean.
//! Each case replays kotlinc's complete ledger from the invocation cache.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_errors_match_kotlinc(&[("SuperInline.kt", source)], &[]);
}

#[test]
fn a_public_inline_function_reports_every_super_qualifier() {
    assert_matches_kotlinc(
        "interface I { fun m(): String = \"I\" }\n\
         open class Base { fun f(): String = \"B\" }\n\
         open class C : Base(), I {\n\
         \x20   public inline fun viaPublic(): String = super.f() + super<I>.m()\n\
         \x20   @PublishedApi internal inline fun viaPublished(): String = super.f()\n\
         \x20   public inline fun viaLambda(): String = { super.f() }()\n\
         \x20   public inline fun viaObject(): String = object { fun run() = super@C.f() }.run()\n\
         }\n",
    );
}

#[test]
fn a_super_of_a_class_the_body_declares_or_a_hidden_body_is_clean() {
    // `reported` is the one error the ledger must hold: kotlinc rejects the program, and krusty
    // must report exactly that error and nothing for the clean forms around it.
    assert_matches_kotlinc(
        "open class Base { fun f(): String = \"B\" }\n\
         open class C : Base() {\n\
         \x20   public inline fun ownSuper(): String = object : C() { fun run() = super.f() }.run()\n\
         \x20   internal inline fun viaInternal(): String = super.f()\n\
         \x20   private inline fun viaPrivate(): String = super.f()\n\
         \x20   fun viaPlain(): String = super.f()\n\
         \x20   public inline fun reported(): String = super.f()\n\
         }\n\
         enum class E { A { inline fun entry(): String = super.toString() } }\n",
    );
}

#[test]
fn an_inner_class_reports_its_own_and_the_outer_super() {
    assert_matches_kotlinc(
        "open class Base { fun f(): String = \"B\" }\n\
         class Outer : Base() {\n\
         \x20   inner class Inner : Base() {\n\
         \x20       inline fun test() { super@Outer.f(); super.f() }\n\
         \x20   }\n\
         }\n",
    );
}
