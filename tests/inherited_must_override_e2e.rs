//! A class that inherits several unrelated implementations of one member must override it, and
//! the diagnostics match kotlinc's: which one, its message and its position.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_named_error_blocks_match_kotlinc(&[("test.kt", source)]);
}

fn assert_accepted(source: &str) {
    common::assert_accepted_like_kotlinc(source);
}

#[test]
fn several_interface_declarations_with_a_body_need_an_override() {
    assert_matches_kotlinc(
        "interface A { fun foo() {} }\n\
         interface B { fun foo() {} }\n\
         interface Abs { fun foo() }\n\
         class X1 : A, B\n\
         class X4 : A, B, Abs\n\
         class Y4 : A, Abs\n\
         class Y5 : Abs, A\n\
         abstract class X6 : A, B\n\
         interface I7 : A, B\n\
         class X12 : A, B { fun foo(x: Int) {} }\n\
         fun loc() { class L : A, B; val o = object : A, B {} }\n",
    );
}

#[test]
fn a_class_implementation_meets_another_implementation() {
    assert_matches_kotlinc(
        "interface A { fun foo() {} }\n\
         open class C { open fun foo() {} }\n\
         open class CF { fun foo() {} }\n\
         class X2 : C(), A\n\
         class X3 : CF(), A\n\
         abstract class X13 : C(), A\n\
         val o = object : C(), A {}\n",
    );
}

#[test]
fn implementations_that_differ_in_visibility_cannot_infer_one() {
    assert_matches_kotlinc(
        "interface TD { fun foo() {} }\n\
         open class CP { open fun foo() {} }\n\
         open class CO { protected open fun foo() {} }\n\
         open class CI { internal open fun foo() {} }\n\
         class Y1 : CP(), TD\n\
         class Y2 : CO(), TD\n\
         class Y3 : CI(), TD\n",
    );
}

#[test]
fn inherited_properties_follow_the_same_rule() {
    assert_matches_kotlinc(
        "interface P1 { val p: Int get() = 1 }\n\
         interface P2 { val p: Int get() = 2 }\n\
         open class CP { open val p: Int = 3 }\n\
         class X10 : P1, P2\n\
         class X11 : CP(), P1\n",
    );
}

#[test]
fn an_override_or_a_single_implementation_is_accepted() {
    assert_accepted(
        "interface A { fun foo() {} }\n\
         interface B { fun foo() {} }\n\
         interface Abs { fun foo() }\n\
         interface TD2 : A\n\
         interface TD3 : A\n\
         interface AO : A { override fun foo() {} }\n\
         open class C { open fun foo() {} }\n\
         open class CB : C(), A { override fun foo() {} }\n\
         class X5 : C(), Abs\n\
         class X8 : A, B { override fun foo() {} }\n\
         class X9 : C(), A { override fun foo() { super<C>.foo() } }\n\
         class Y7 : CB(), A\n\
         class Y9 : TD2, TD3\n\
         class Y10 : A, TD2\n\
         class Y11 : AO, A\n\
         class Y12 : AO, TD3\n\
         abstract class Y13 : Abs, Abs2\n\
         interface Abs2 { fun foo() }\n",
    );
}

const LIBRARY: &str = "package lib\n\
     interface A { fun foo() {} }\n\
     interface B { fun foo() {} }\n\
     interface Abs { fun foo() }\n\
     open class C { open fun foo() {} }\n\
     open class CO { protected open fun foo() {} }\n\
     interface P1 { val p: Int get() = 1 }\n\
     interface P2 { val p: Int get() = 2 }\n";

fn library() -> std::path::PathBuf {
    common::kotlinc_library(LIBRARY).expect("kotlinc builds the library")
}

#[test]
fn members_inherited_from_a_library_follow_the_same_rule() {
    common::assert_error_blocks_match_kotlinc_against(
        &[(
            "test.kt",
            "import lib.*\n\
             class X1 : A, B\n\
             class X2 : C(), A\n\
             class X3 : CO(), A\n\
             class X4 : P1, P2\n\
             class X5 : A, Abs\n\
             val o = object : A, B {}\n",
        )],
        &library(),
    );
}

#[test]
fn library_members_with_one_implementation_or_an_override_are_accepted() {
    common::assert_accepted_like_kotlinc_against(
        &[(
            "test.kt",
            "import lib.*\n\
             class X1 : A, B { override fun foo() {} }\n\
             class X2 : C(), Abs\n\
             class X3 : A, Abs { override fun foo() {} }\n\
             abstract class X4 : A, Abs\n\
             class X5 : A, B { override fun foo() { super<A>.foo() } }\n",
        )],
        &library(),
    );
}

#[test]
fn collection_types_that_a_class_extends_and_implements_are_accepted() {
    assert_accepted(
        "class E : java.util.AbstractList<String>(), List<String> { override val size = 0; override fun get(index: Int) = \"\" }\n\
         class H : HashMap<String, Int>(), Map<String, Int>\n\
         class F : java.util.AbstractCollection<String>(), Collection<String> { override val size = 0; override fun iterator(): Iterator<String> = emptyList<String>().iterator() }\n\
         class I : Iterator<String>, MutableIterator<String> { override fun hasNext() = false; override fun next() = \"\"; override fun remove() {} }\n",
    );
}

#[test]
fn a_delegated_interface_stands_for_its_members_but_nothing_else() {
    assert_matches_kotlinc(
        "interface A { fun foo() {} }\n\
         interface B { fun foo() {} }\n\
         interface M\n\
         interface N { fun bar() {} }\n\
         interface O { fun bar() {} }\n\
         class D1(a: A) : A by a, B\n\
         class D2(m: M) : A, B, M by m\n\
         class D3(n: N) : N by n, O\n",
    );
}

#[test]
fn a_supertype_that_reconciles_members_still_meets_unrelated_branches() {
    assert_matches_kotlinc(
        "interface A { fun foo() }\n\
         interface B { fun foo() }\n\
         interface T : A, B\n\
         open class Base { open fun foo() {} }\n\
         open class Prot { protected open fun foo() {} }\n\
         class E1 : Base(), T\n\
         class E2 : Prot(), T\n",
    );
}

#[test]
fn a_delegated_interface_hides_the_overrides_of_its_members() {
    assert_accepted(
        "interface Base { fun test() = \"Base\" }\n\
         interface Base2 : Base { override fun test() = \"Base2\" }\n\
         interface Base3 : Base { override fun test() = \"Base3\" }\n\
         class Impl : Base\n\
         class Impl2 : Base2\n\
         fun box() {\n\
         \x20   object : Base2, Base3, Base by Impl() {}\n\
         \x20   object : Base2 by Impl2(), Base3, Base {}\n\
         }\n",
    );
}
