//! A constructor header cannot read the instance under construction: `this`, or a member of it
//! reached implicitly, before the supertype constructor has run. Both forms carry kotlinc's
//! `INSTANCE_ACCESS_BEFORE_SUPER_CALL` name at kotlinc's position.

use super::common;

#[test]
fn a_member_read_in_a_super_call_argument_is_an_instance_access_before_the_super_call() {
    common::assert_error_names_match_kotlinc(
        "open class Base(x: Any)\n\
         class A : Base {\n\
         \x20   val property = 1\n\
         \x20   constructor() : super(property)\n\
         \x20   constructor(a: Int) : super(property + a)\n\
         }\n",
    );
}

#[test]
fn this_in_a_super_call_argument_is_an_instance_access_before_the_super_call() {
    common::assert_error_names_match_kotlinc(
        "open class Base(x: Any)\n\
         class A : Base {\n\
         \x20   constructor() : super(this)\n\
         \x20   constructor(a: Int) : super(this.hashCode())\n\
         }\n",
    );
}

#[test]
fn a_member_call_in_a_super_call_argument_is_an_instance_access_before_the_super_call() {
    common::assert_error_names_match_kotlinc(
        "open class Base(x: Any)\n\
         class A : Base {\n\
         \x20   fun member() = 1\n\
         \x20   constructor() : super(member())\n\
         \x20   constructor(a: Int) : super(member() + a)\n\
         }\n",
    );
}

#[test]
fn an_outer_function_wins_over_the_member_of_the_class_under_construction() {
    common::assert_accepted_like_kotlinc(
        "open class Base(x: Any)\n\
         fun member() = 1\n\
         class A : Base {\n\
         \x20   fun member() = 2\n\
         \x20   constructor() : super(member())\n\
         }\n",
    );
}

#[test]
fn an_outer_property_wins_over_the_member_of_the_class_under_construction() {
    common::assert_accepted_like_kotlinc(
        "open class Base(x: Any)\n\
         val property = 4\n\
         class B : Base {\n\
         \x20   val property = 5\n\
         \x20   constructor() : super(property)\n\
         }\n",
    );
}

#[test]
fn an_inapplicable_outer_function_does_not_hide_the_member_under_construction() {
    common::assert_error_names_match_kotlinc(
        "open class Base(x: Any)\n\
         fun member(a: String) = 1\n\
         class A : Base {\n\
         \x20   fun member() = 2\n\
         \x20   constructor() : super(member())\n\
         }\n",
    );
}

#[test]
fn an_outer_callable_property_wins_over_the_member_function_under_construction() {
    common::assert_accepted_like_kotlinc(
        "open class Base(x: Any)\n\
         val action: () -> Int = { 1 }\n\
         class A : Base {\n\
         \x20   fun action() = 2\n\
         \x20   constructor() : super(action())\n\
         }\n",
    );
}

#[test]
fn a_function_valued_member_property_in_a_super_call_argument_is_an_instance_access() {
    common::assert_error_names_match_kotlinc(
        "open class Base(x: Any)\n\
         class A : Base {\n\
         \x20   val f: () -> Int = { 1 }\n\
         \x20   constructor() : super(f())\n\
         }\n",
    );
}

#[test]
fn an_outer_member_with_wrong_argument_types_outranks_the_member_under_construction() {
    common::assert_error_names_match_kotlinc(
        "open class Base<T>(p: Any?) {\n\
         \x20   fun foo1(t: T) {}\n\
         }\n\
         class D : Base<Int>(\"\") {\n\
         \x20   inner class B : Base<String> {\n\
         \x20       constructor() : super(foo1(\"\"))\n\
         \x20       constructor(x: Int) : super(foo1(1))\n\
         \x20   }\n\
         }\n",
    );
}

#[test]
fn the_class_under_construction_does_not_shadow_an_enclosing_dsl_receiver() {
    common::assert_accepted_like_kotlinc(
        "@DslMarker\n\
         annotation class Dsl\n\
         abstract class Context(val state: String?)\n\
         @Dsl\n\
         abstract class Themed(state: String?) : Context(state)\n\
         abstract class Absolute(state: String?) : Themed(state)\n\
         fun Themed.absolute() {\n\
         \x20   object : Absolute(state) {}\n\
         \x20   class Local : Absolute(state)\n\
         }\n",
    );
}

#[test]
fn legacy_resolution_leaves_a_primary_constructor_header_to_the_enclosing_scope() {
    common::assert_accepted_like_kotlinc(
        "// LANGUAGE: -ImprovedResolutionInSecondaryConstructors\n\
         abstract class Base(x: Any)\n\
             interface Named\n\
             object Unnamed : Named\n\
             class Host {\n\
             \x20   private val name = \"outer\"\n\
             \x20   private val named = Unnamed\n\
             \x20   private fun label() = 1\n\
             \x20   inner class D : Named by named {\n\
             \x20       val named = Unnamed\n\
             \x20   }\n\
             \x20   inner class A : Base(name)\n\
             \x20   inner class B(val v: Any = label()) : Base(label()) {\n\
             \x20       fun label() = 2\n\
             \x20   }\n\
             \x20   val c = object : Base(name) {}\n\
             }\n",
    );
}

#[test]
fn legacy_resolution_binds_a_secondary_constructor_header_to_its_own_member_first() {
    let source = "// LANGUAGE: -ImprovedResolutionInSecondaryConstructors\n\
         abstract class Base(x: Any)\n\
             class Host {\n\
             \x20   private val name = \"outer\"\n\
             \x20   private fun label() = 1\n\
             \x20   inner class A : Base {\n\
             \x20       constructor() : super(name)\n\
             \x20       constructor(a: Int) : super(label()) {}\n\
             \x20       constructor(a: String, b: Any = name) : super(a)\n\
             \x20       val name = \"inner\"\n\
             \x20       fun label() = 2\n\
             \x20   }\n\
             }\n";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", source)],
        &common::language_directives::kotlinc_args(source),
    );
}

#[test]
fn a_superclass_companion_does_not_make_the_member_under_construction_readable() {
    common::assert_error_names_match_kotlinc(
        "open class Base(val owner: Any) {\n\
         \x20   companion object\n\
         }\n\
         class D : Base(owner)\n",
    );
}
