//! A `super` call that selects no member uses kotlinc's diagnostics.
//!
//! The failure used to be one krusty-only line, `krusty: unresolved super method '…'`, whether the
//! name was absent, the arguments did not fit, the member was abstract, or it was private. kotlinc
//! reports each of those the way it reports any other call.

use super::common;

fn reject(tag: &str, source: &str) {
    let result = common::compiler_diagnostics(&[("Main.kt", source)], &[]);
    common::expect_identical_rejection(&result, tag);
}

#[test]
fn a_missing_super_method_on_one_class_names_that_class() {
    reject(
        "one class",
        "open class Base\n\
class Child : Base() {\n\
    fun go() {\n\
        super.missing()\n\
    }\n\
}\n",
    );
}

#[test]
fn a_missing_super_method_with_no_declared_supertype_names_any() {
    reject(
        "implicit Any",
        "class Child {\n\
    fun go() {\n\
        super.missing()\n\
    }\n\
}\n",
    );
}

#[test]
fn a_missing_super_method_on_one_interface_names_that_interface() {
    reject(
        "one interface",
        "interface I\n\
class Child : I {\n\
    fun go() {\n\
        super.missing()\n\
    }\n\
}\n",
    );
}

#[test]
fn a_missing_super_method_on_two_interfaces_names_no_receiver() {
    reject(
        "two interfaces",
        "interface I\n\
interface J\n\
class Child : I, J {\n\
    fun go() {\n\
        super.missing()\n\
    }\n\
}\n",
    );
}

#[test]
fn a_missing_super_method_on_a_class_and_an_interface_names_no_receiver() {
    reject(
        "class and interface",
        "interface I\n\
open class Base\n\
class Child : Base(), I {\n\
    fun go() {\n\
        super.missing()\n\
    }\n\
}\n",
    );
}

#[test]
fn a_qualified_super_names_the_selected_supertype() {
    reject(
        "qualified super",
        "interface I {\n\
    fun update(e: String) {}\n\
}\n\
open class Base {\n\
    open fun update(e: String) {}\n\
}\n\
class Child : Base(), I {\n\
    override fun update(e: String) {\n\
        super<I>.missing()\n\
        super<Base>.missing()\n\
    }\n\
}\n",
    );
}

#[test]
fn a_missing_super_method_names_the_applied_type_arguments() {
    reject(
        "applied type arguments",
        "open class Base<T>\n\
class Child : Base<String>() {\n\
    fun go() { super.missing() }\n\
}\n",
    );
}

#[test]
fn a_super_call_with_the_wrong_arguments_reports_the_argument() {
    reject(
        "wrong arguments",
        "open class Base {\n\
    open fun update(e: String) {}\n\
}\n\
class Child : Base() {\n\
    fun go() {\n\
        super.update()\n\
        super.update(1)\n\
    }\n\
}\n",
    );
}

#[test]
fn a_super_call_that_matches_no_overload_reports_the_argument_type() {
    reject(
        "two overloads",
        "open class Base {\n\
    open fun update(e: String) {}\n\
    open fun update(e: String, n: Int) {}\n\
}\n\
class Child : Base() {\n\
    fun go() {\n\
        super.update(1)\n\
    }\n\
}\n",
    );
}

#[test]
fn an_abstract_super_call_cannot_be_accessed_directly() {
    reject(
        "abstract",
        "abstract class Base {\n\
    abstract fun update(e: String)\n\
}\n\
class Child : Base() {\n\
    override fun update(e: String) {\n\
        super.update(e)\n\
    }\n\
}\n",
    );
}

#[test]
fn an_abstract_overload_is_abstract_even_when_a_concrete_overload_exists() {
    reject(
        "abstract overload beside a concrete one",
        "abstract class Base {\n\
    abstract fun f(e: String)\n\
    open fun f(n: Int) {}\n\
}\n\
class Child : Base() {\n\
    override fun f(e: String) {\n\
        super.f(\"x\")\n\
    }\n\
}\n",
    );
}

#[test]
fn an_abstract_super_call_keeps_explicit_type_arguments() {
    reject(
        "explicit type arguments",
        "abstract class Base {\n\
    abstract fun <T> update(e: T)\n\
}\n\
class Child : Base() {\n\
    override fun <T> update(e: T) {\n\
        super.update<String>(1)\n\
    }\n\
}\n",
    );
}

#[test]
fn an_abstract_super_call_also_reports_argument_errors() {
    reject(
        "abstract arguments",
        "abstract class Base {\n\
    abstract fun update(e: String)\n\
}\n\
class Child : Base() {\n\
    override fun update(e: String) {\n\
        super.update()\n\
        super.update(1)\n\
    }\n\
}\n",
    );
}

#[test]
fn a_private_super_method_is_invisible() {
    reject(
        "private",
        "open class Base {\n\
    private fun hidden() {}\n\
    protected open fun shown() {}\n\
}\n\
class Child : Base() {\n\
    fun go() {\n\
        super.hidden()\n\
        super.shown()\n\
    }\n\
}\n",
    );
}

#[test]
fn a_super_call_of_an_interface_default_is_accepted() {
    let source = "interface I {\n\
    fun update(e: String) {}\n\
}\n\
class Child : I {\n\
    override fun update(e: String) {\n\
        super.update(e)\n\
    }\n\
}\n";
    let result = common::compiler_diagnostics(&[("Main.kt", source)], &[]);
    assert_eq!(
        result.reference_code, 0,
        "kotlinc rejected an interface default: {}",
        result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, 0,
        "krusty rejected an interface default: {}{}",
        result.krusty_stdout, result.krusty_stderr
    );
}

#[test]
fn a_missing_super_method_on_a_library_class_names_the_applied_class() {
    let source = "class Listed : ArrayList<String>() {\n\
    fun go() { super.missing() }\n\
}\n";
    let stdlib = common::stdlib_jar();
    let result =
        common::compiler_diagnostics(&[("Main.kt", source)], std::slice::from_ref(&stdlib));
    common::expect_identical_rejection(&result, "library class");
}
