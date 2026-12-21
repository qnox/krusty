//! A constructor call whose class type parameter nothing constrains: no argument, written type
//! argument, expected type or enclosing call. kotlinc reports `cannot infer type for type
//! parameter` at the callee, as it does for a generic function result (`val x = make()`); krusty
//! completed the parameter to its declared bound and accepted the call. A self type
//! (`SELF : Builder<SELF>` in `Builder`) is the one such parameter Kotlin completes, and only when
//! its bound names no other formal: `MB("v")` for `MB<T, SELF : MB<T, SELF>>` is still reported.

use super::common;

const CLASSES: &str = "class C<T : Comparable<T>>(val n: Int)\n\
    class D<T>(val n: Int)\n\
    class P<A, B>(val a: A)\n\
    class KB<T : KB<T>>(val n: Int)\n\
    open class MB<T, SELF : MB<T, SELF>>(val v: T)\n\
    class Seq<T : CharSequence>(val x: T)\n\
    class Named<T : CharSequence>(val n: Int = 0, val x: T)\n";

#[test]
fn an_unconstrained_constructor_type_parameter_is_not_inferred() {
    let main = "fun use(c: C<String>) = c.n\n\
        class Tree<T>(val label: String) {\n\
            fun copy(): Tree<T> { val t = Tree<T>(label); return t }\n\
        }\n\
        fun box(): String {\n\
            val c = C(1)\n\
            val d = D(2)\n\
            val p = P(3)\n\
            val kb = KB(4)\n\
            val mb = MB(\"v\")\n\
            val typed: C<Int> = C(5)\n\
            val written = D<String>(6)\n\
            use(C(7))\n\
            val s: CharSequence = \"\"\n\
            val seq = Seq(s)\n\
            val named = Named(x = s)\n\
            when (s) { \"c\" -> D(8) }\n\
            return \"OK\"\n\
        }\n";
    let result = common::compiler_diagnostics(&[("Classes.kt", CLASSES), ("Main.kt", main)], &[]);
    common::expect_identical_rejection(&result, "uninferred_constructor_type_parameter");
}

#[test]
fn a_dependency_constructor_type_parameter_is_not_inferred_either() {
    let lib = format!("package lib\n{CLASSES}");
    let Some(classes) = common::compile_lib("uninferred_constructor_dependency", &lib) else {
        return;
    };
    let main = "import lib.*\n\
        fun box(): String {\n\
            val c = C(1)\n\
            val p = P(\"a\")\n\
            val kb = KB(2)\n\
            val typed: D<Int> = D(3)\n\
            val s: CharSequence = \"\"\n\
            val seq = Seq(s)\n\
            val named = Named(x = s)\n\
            return \"OK\"\n\
        }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", main)], &[classes]);
    common::expect_identical_rejection(&result, "uninferred_dependency_constructor");
}

#[test]
fn every_unconstrained_joined_branch_is_still_rejected() {
    let main = "class D<T>(val n: Int)\n\
        fun box(flag: Boolean): String {\n\
            if (flag) D(1) else D(2)\n\
            when (flag) { true -> D(3); else -> D(4) }\n\
            return \"OK\"\n\
        }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", main)], &[]);
    common::expect_identical_rejection(&result, "all unconstrained joined constructors");
}

#[test]
fn value_conditionals_complete_each_open_source_constructor_call() {
    let main = "class D<T>(val n: Int)\n\
        fun box(flag: Boolean): String {\n\
            val fromIf = if (flag) D(1) else D(2)\n\
            val fromWhen = when (flag) { true -> D(3); else -> D(4) }\n\
            val fromElvis = null ?: D(5)\n\
            val fromTry = try { D(6) } catch (ignored: Exception) { D(7) }\n\
            return \"OK\"\n\
        }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", main)], &[]);
    common::expect_identical_rejection(&result, "source conditional constructor completion");
}

#[test]
fn value_conditionals_complete_each_open_dependency_constructor_call() {
    let Some(classes) = common::compile_lib(
        "uninferred_conditional_constructor_dependency",
        "package lib\nclass D<T>(val n: Int)\n",
    ) else {
        return;
    };
    let main = "import lib.D\n\
        fun box(flag: Boolean): String {\n\
            val fromIf = if (flag) D(1) else D(2)\n\
            val fromWhen = when (flag) { true -> D(3); else -> D(4) }\n\
            val fromElvis = null ?: D(5)\n\
            val fromTry = try { D(6) } catch (ignored: Exception) { D(7) }\n\
            return \"OK\"\n\
        }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", main)], &[classes]);
    common::expect_identical_rejection(&result, "dependency conditional constructor completion");
}

#[test]
fn a_rejected_dependency_constructor_does_not_publish_inference_evidence() {
    let Some(classes) = common::compile_lib(
        "uninferred_private_constructor_dependency",
        "package lib\nclass Hidden<T> private constructor()\n",
    ) else {
        return;
    };
    let main = "import lib.Hidden\nfun box(): String { Hidden(); return \"OK\" }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", main)], &[classes]);
    common::expect_identical_rejection(&result, "rejected dependency constructor evidence");
}

/// A `_` placeholder leaves its formal to inference; kotlinc reports an uninferable one at the
/// placeholder. A sibling also completes a constructor whose provisional bound is still symbolic
/// (`C<Comparable<T>>`).
#[test]
fn a_placeholder_and_a_symbolic_bound_branch_follow_kotlinc() {
    let main = "class P<A, B>(val a: A)\n\
        class C<T : Comparable<T>>(val n: Int)\n\
        fun box(flag: Boolean): String {\n\
            val p = P<String, _>(\"x\")\n\
            if (flag) C(1) else C<String>(2)\n\
            val c = if (flag) C(3) else C<String>(4)\n\
            return \"OK\"\n\
        }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", main)], &[]);
    common::expect_identical_rejection(&result, "placeholder and symbolic bound branch");
}

/// A sibling that is not the constructor's class constrains nothing: kotlinc reports the open
/// constructor branch alone.
#[test]
fn an_unrelated_sibling_leaves_the_constructor_branch_uninferred() {
    let main = "class D<T>(val n: Int)\n\
        class E<T>(val n: Int)\n\
        fun box(flag: Boolean): String {\n\
            val other = if (flag) D(1) else E<String>(2)\n\
            val text = if (flag) D(3) else \"x\"\n\
            return \"OK\"\n\
        }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", main)], &[]);
    common::expect_identical_rejection(&result, "unrelated joined sibling");
}
