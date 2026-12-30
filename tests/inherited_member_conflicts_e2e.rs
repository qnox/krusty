//! kotlinc's CONFLICTING_INHERITED_MEMBERS, compared with kotlinc's complete error ledger. A class
//! inherits conflicting members when one override slot mixes regular and suspending functions, or
//! when two inherited callables share their parameter types and differ only in how many type
//! parameters they declare. Every fixture is abstract or an interface where it would otherwise
//! also owe an unimplemented member.

use super::common;

fn assert_matches_kotlinc(file: &str, source: &str) {
    common::assert_errors_match_kotlinc(&[(file, source)], &[]);
}

#[test]
fn a_generic_and_a_non_generic_function_of_one_signature_conflict_in_an_interface() {
    assert_matches_kotlinc(
        "GenericAndPlain.kt",
        "interface Generic { fun <T> some(s: String): T }\n\
         interface Plain { fun some(text: String) = \"\" }\n\
         interface Both : Generic, Plain\n",
    );
}

#[test]
fn the_conflict_follows_the_written_supertype_order_and_is_reported_again_by_a_subclass() {
    assert_matches_kotlinc(
        "SupertypeOrder.kt",
        "open class Generic { fun <T> some(s: String): T = null!! }\n\
         interface Plain { fun some(text: String) = \"\" }\n\
         open class First : Generic(), Plain\n\
         class Reversed : Plain, Generic()\n\
         open class Again : First()\n",
    );
}

#[test]
fn a_declaring_class_is_named_by_its_simple_name_wherever_it_is_declared() {
    assert_matches_kotlinc(
        "Labels.kt",
        "open class Generic { fun <T> some(s: String): T = null!! }\n\
         interface Plain { fun some(text: String) = \"\" }\n\
         class Outer { class Nested : Generic(), Plain }\n\
         object Single : Generic(), Plain\n\
         fun local() {\n\
         \x20   class Local : Generic(), Plain\n\
         \x20   val anonymous = object : Generic(), Plain {}\n\
         }\n",
    );
}

#[test]
fn functions_that_differ_in_their_type_parameter_count_by_more_than_one_conflict() {
    assert_matches_kotlinc(
        "Counts.kt",
        "interface One { fun <T> f(a: Int, b: String): T }\n\
         interface Two { fun <T, U> f(a: Int, b: String): U }\n\
         interface Both : One, Two\n",
    );
}

#[test]
fn a_type_parameter_in_the_parameters_keeps_a_function_out_of_the_comparison() {
    assert_matches_kotlinc(
        "OwnParameter.kt",
        "interface Generic { fun <T> f(a: T): Int }\n\
         interface Plain { fun f(a: Any?): Int }\n\
         interface Receiver { fun <T> T.g(): Int }\n\
         interface Plain2 { fun Any?.g(): Int }\n\
         interface Fine : Generic, Plain, Receiver, Plain2\n\
         interface Check { fun <T> h(): Int }\n\
         interface Check2 { fun h(): Int }\n\
         interface Broken : Check, Check2\n",
    );
}

#[test]
fn a_class_reports_only_its_first_type_parameter_conflict() {
    assert_matches_kotlinc(
        "OncePerClass.kt",
        "interface Generic { fun <T> f(x: Int): T\n\
         \x20   fun <T> g(x: Int): T }\n\
         interface Plain { fun f(x: Int): Int\n\
         \x20   fun g(x: Int): Int }\n\
         interface Both : Generic, Plain\n",
    );
}

#[test]
fn members_declared_by_one_class_do_not_conflict_in_its_subclasses() {
    assert_matches_kotlinc(
        "SameDeclaringClass.kt",
        "open class Base {\n\
         \x20   fun <T> some(s: String): T = null!!\n\
         \x20   fun some(text: String) = \"\"\n\
         }\n\
         open class Child : Base()\n\
         interface Generic { fun <T> other(s: String): T }\n\
         interface Plain { fun other(s: String): Int }\n\
         interface Broken : Generic, Plain\n",
    );
}

#[test]
fn a_regular_and_a_suspending_function_of_one_signature_conflict_in_an_intersection() {
    assert_matches_kotlinc(
        "Intersection.kt",
        "interface Regular { fun foo() }\n\
         interface Suspending { suspend fun foo() }\n\
         interface AlsoSuspending { suspend fun foo() }\n\
         abstract class Mixed : Regular, Suspending\n\
         abstract class Alike : Suspending, AlsoSuspending\n\
         abstract class Three : Regular, Suspending, AlsoSuspending\n",
    );
}

#[test]
fn every_mixed_signature_of_an_intersection_is_reported_in_declaration_order() {
    assert_matches_kotlinc(
        "EveryMixedSignature.kt",
        "interface Regular { fun foo()\n\
         \x20   fun bar() }\n\
         interface Suspending { suspend fun foo()\n\
         \x20   suspend fun bar() }\n\
         abstract class Mixed : Regular, Suspending\n",
    );
}

#[test]
fn an_override_of_mixed_functions_conflicts_at_its_name() {
    assert_matches_kotlinc(
        "Override.kt",
        "interface Regular { fun foo() }\n\
         interface Suspending { suspend fun foo() }\n\
         interface AlsoSuspending { suspend fun foo() }\n\
         abstract class Declared : Regular, Suspending { abstract override fun foo() }\n\
         class Suspends : Regular, Suspending { override suspend fun foo() {} }\n\
         class Three : Regular, Suspending, AlsoSuspending { override fun foo() {} }\n",
    );
}

#[test]
fn a_superclass_function_conflicts_with_a_suspending_interface_function() {
    assert_matches_kotlinc(
        "Superclass.kt",
        "open class Base { open fun bar() {} }\n\
         interface Suspending { suspend fun bar() }\n\
         abstract class Inherits : Base(), Suspending\n\
         class Overrides : Base(), Suspending { override fun bar() {} }\n",
    );
}

#[test]
fn an_override_of_a_substituted_member_names_the_class_that_applies_the_substitution() {
    assert_matches_kotlinc(
        "Substituted.kt",
        "interface Generic<T> { fun put(t: T) }\n\
         interface Suspending { suspend fun put(t: String) }\n\
         abstract class Inherits : Generic<String>, Suspending\n",
    );
}

#[test]
fn functions_of_other_signatures_stay_out_of_a_conflict() {
    assert_matches_kotlinc(
        "Distinct.kt",
        "interface Regular { fun foo(a: Int) }\n\
         interface Suspending { suspend fun foo(a: String) }\n\
         interface Other { suspend fun foo(a: Int, b: Int) }\n\
         abstract class Fine : Regular, Suspending, Other\n\
         interface Generic { fun <T> bar(): T }\n\
         interface Plain { fun bar(a: Int): Int }\n\
         interface AlsoFine : Generic, Plain\n\
         interface Marker { suspend fun foo(a: Int) }\n\
         interface Mixed : Regular, Marker\n",
    );
}
