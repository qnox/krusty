//! `@DslMarker` scope control: an implicit receiver is out of scope when a nearer receiver shares
//! one of its markers, so a member call, property read or context argument that binds it
//! implicitly is rejected, while an explicit receiver or label still reaches it. Every program is
//! compared against kotlinc's complete diagnostics.

use super::common;

const SCOPES: &str = "@DslMarker\n\
    annotation class Dsl\n\
    @DslMarker\n\
    annotation class OtherDsl\n\
    @Dsl\n\
    class Outer {\n\
    \x20   val value: Int = 1\n\
    \x20   fun outerMember() {}\n\
    }\n\
    @Dsl\n\
    class Inner\n\
    @OtherDsl\n\
    class Unrelated\n\
    fun outer(block: Outer.() -> Unit) = Outer().block()\n\
    fun inner(block: Inner.() -> Unit) = Inner().block()\n\
    fun unrelated(block: Unrelated.() -> Unit) = Unrelated().block()\n";

fn assert_matches_kotlinc(body: &str) {
    let source = format!("{SCOPES}{body}");
    common::assert_error_blocks_match_kotlinc(&[("test.kt", source.as_str())], &[]);
}

#[test]
fn nearer_receiver_with_the_same_marker_hides_the_outer_one() {
    assert_matches_kotlinc(
        "fun test() {\n\
        \x20   outer {\n\
        \x20       inner {\n\
        \x20           outerMember()\n\
        \x20           val v = value\n\
        \x20       }\n\
        \x20   }\n\
        }\n",
    );
}

#[test]
fn a_hidden_receiver_binding_is_reported_as_dsl_scope_violation() {
    // The call, read and callable-reference forms each carry kotlinc's factory name and position.
    let source = format!(
        "{SCOPES}fun takes(block: () -> Unit) = block()\n\
        fun test() {{\n\
        \x20   outer {{\n\
        \x20       inner {{\n\
        \x20           outerMember()\n\
        \x20           val v = value\n\
        \x20           takes(::outerMember)\n\
        \x20       }}\n\
        \x20   }}\n\
        }}\n"
    );
    common::assert_error_names_match_kotlinc(&source);
}

#[test]
fn a_callable_reference_binding_a_hidden_receiver_is_rejected_at_its_name() {
    assert_matches_kotlinc(
        "fun takes(block: () -> Unit) = block()\n\
        fun test() {\n\
        \x20   outer {\n\
        \x20       takes(::outerMember)\n\
        \x20       inner {\n\
        \x20           takes(::outerMember)\n\
        \x20           takes(this@outer::outerMember)\n\
        \x20       }\n\
        \x20   }\n\
        }\n",
    );
}

fn assert_box_same_as_kotlinc(body: &str, stem: &str) {
    let source = format!("{SCOPES}{body}");
    common::expect_box_same_as_kotlinc(&source, stem);
}

#[test]
fn explicit_receivers_and_labels_still_reach_the_outer_receiver() {
    assert_box_same_as_kotlinc(
        "fun box(): String {\n\
        \x20   var result = \"\"\n\
        \x20   outer {\n\
        \x20       inner {\n\
        \x20           this@outer.outerMember()\n\
        \x20           result = if (this@outer.value == 1) \"OK\" else \"FAIL\"\n\
        \x20       }\n\
        \x20   }\n\
        \x20   return result\n\
        }\n",
        "DslMarkerExplicitReceiverRun",
    );
}

#[test]
fn a_nearer_receiver_with_another_marker_does_not_hide_the_outer_one() {
    assert_box_same_as_kotlinc(
        "fun box(): String {\n\
        \x20   var result = \"\"\n\
        \x20   outer {\n\
        \x20       unrelated {\n\
        \x20           outerMember()\n\
        \x20           result = if (value == 1) \"OK\" else \"FAIL\"\n\
        \x20       }\n\
        \x20   }\n\
        \x20   return result\n\
        }\n",
        "DslMarkerOtherMarkerRun",
    );
}

#[test]
fn a_context_argument_filled_from_a_hidden_receiver_is_rejected() {
    assert_matches_kotlinc(
        "context(_: Outer)\n\
        fun contextFun() {}\n\
        fun test() {\n\
        \x20   outer {\n\
        \x20       contextFun()\n\
        \x20       inner {\n\
        \x20           contextFun()\n\
        \x20       }\n\
        \x20   }\n\
        }\n",
    );
}

const TYPE_USE_SCOPES: &str = "@DslMarker\n\
    @Target(AnnotationTarget.TYPE)\n\
    annotation class TypeDsl\n\
    class A { fun a() {} }\n\
    class B { fun b() {} }\n";

fn assert_type_use_matches_kotlinc(body: &str) {
    let source = format!("{TYPE_USE_SCOPES}{body}");
    common::assert_error_blocks_match_kotlinc(&[("test.kt", source.as_str())], &[]);
}

#[test]
fn a_receiver_annotated_in_its_function_type_hides_the_outer_receiver() {
    assert_type_use_matches_kotlinc(
        "fun withA(block: (@TypeDsl A).() -> Unit) {}\n\
        fun withB(block: (@TypeDsl B).() -> Unit) {}\n\
        fun test() {\n\
        \x20   withA {\n\
        \x20       a()\n\
        \x20       withB {\n\
        \x20           a()\n\
        \x20           this@withA.a()\n\
        \x20           b()\n\
        \x20       }\n\
        \x20   }\n\
        }\n",
    );
}

#[test]
fn a_receiver_alias_inherits_its_declared_dsl_marker() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "test.kt",
            "
@DslMarker
@Target(AnnotationTarget.CLASS, AnnotationTarget.TYPEALIAS)
annotation class Marker

@Marker
class Outer { fun access() {} }
class Leaf

@Marker
typealias ScopedLeaf = Leaf
typealias IndirectLeaf = ScopedLeaf

fun outer(block: Outer.() -> Unit) = Outer().block()
fun scoped(block: ScopedLeaf.() -> Unit) = Leaf().block()
fun indirect(block: IndirectLeaf.() -> Unit) = Leaf().block()
fun plain(block: Leaf.() -> Unit) = Leaf().block()

fun test() {
    outer {
        plain { access() }
        scoped { access() }
        indirect { access() }
    }
}
",
        )],
        &[],
    );
}

#[test]
fn an_annotated_function_type_hides_the_outer_receiver() {
    assert_type_use_matches_kotlinc(
        "fun withA(block: @TypeDsl A.() -> Unit) {}\n\
        fun withB(block: @TypeDsl B.() -> Unit) {}\n\
        fun test() {\n\
        \x20   withA {\n\
        \x20       withB {\n\
        \x20           a()\n\
        \x20           b()\n\
        \x20       }\n\
        \x20   }\n\
        }\n",
    );
}

#[test]
fn a_substituted_annotated_receiver_hides_the_outer_receiver() {
    assert_type_use_matches_kotlinc(
        "fun <T> with(block: (@TypeDsl T).() -> Unit) {}\n\
        fun <E> withOther(block: (@TypeDsl E).() -> Unit) {}\n\
        fun test() {\n\
        \x20   with<A> {\n\
        \x20       a()\n\
        \x20       withOther<B> {\n\
        \x20           a()\n\
        \x20           this@with.a()\n\
        \x20           b()\n\
        \x20       }\n\
        \x20   }\n\
        }\n",
    );
}

#[test]
fn a_type_use_annotation_on_a_function_type_does_not_distinguish_overloads() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "@Target(AnnotationTarget.TYPE)\n\
            annotation class Ann\n\
            fun f(block: @Ann () -> Unit) {}\n\
            fun f(block: () -> Unit) {}\n\
            class Host {\n\
            \x20   fun g(block: (@Ann Int) -> Unit) {}\n\
            \x20   fun g(block: (Int) -> Unit) {}\n\
            }\n",
        )],
        &[],
    );
}

const LIBRARY_DSL: &str = "package lib\n\
    @DslMarker\n\
    @Target(AnnotationTarget.TYPE)\n\
    annotation class TypeDsl\n\
    class A { fun a() {} }\n\
    class B { fun b() {} }\n\
    fun withA(block: (@TypeDsl A).() -> Unit) {}\n\
    fun withB(block: (@TypeDsl B).() -> Unit) {}\n\
    fun withWholeA(block: @TypeDsl A.() -> Unit) {}\n\
    fun withWholeB(block: @TypeDsl B.() -> Unit) {}\n";

/// A library's function type carries its type-use annotations in `@Metadata`, so a consumer's
/// nested lambdas hide the outer receiver exactly as when the functions are declared in source.
#[test]
fn a_library_function_type_annotation_hides_the_outer_receiver() {
    let library = common::kotlinc_library(LIBRARY_DSL).expect("reference toolchain");
    let consumer = "import lib.*\n\
        fun test() {\n\
        \x20   withA {\n\
        \x20       a()\n\
        \x20       withB {\n\
        \x20           a()\n\
        \x20           this@withA.a()\n\
        \x20           b()\n\
        \x20       }\n\
        \x20   }\n\
        \x20   withWholeA {\n\
        \x20       withWholeB {\n\
        \x20           a()\n\
        \x20           b()\n\
        \x20       }\n\
        \x20   }\n\
        }\n";
    common::assert_error_blocks_match_kotlinc_against(&[("test.kt", consumer)], &library);
}
