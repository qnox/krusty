//! Exact type and inference diagnostic cases against kotlinc.

use super::diagnostics_parity_support::assert_error_parity;

#[test]
fn type_and_inference_errors_match_kotlinc_exactly() {
    // Snippets within krusty's subset that produce a diagnostic kotlinc also produces identically.
    let cases = [
        "fun f(): Int = q",
        // A missing callee is the ordinary UNRESOLVED_REFERENCE diagnostic, not a distinct
        // "unresolved function" error. Cover both function- and constructor-shaped calls.
        "fun use(): Int { noSuchFunction(); return 0 }",
        "fun use(): Any = NoSuchClass(1)",
        // A qualified expression commits to its lexical root before resolving later segments.
        // `java` is the local Int here, not the lower-priority JDK package, so both compilers must
        // diagnose `io` and must not backtrack to `java.io.File`.
        "fun f() { val java = 1; val file = java.io.File(\"A\") }",
        // The same rule applies to a top-level property root: package lookup is considered only when
        // the expression/value scope has no winning declaration named `java`.
        "val java = 1\nfun f() { val file = java.io.File(\"A\") }",
        "class Producer<out T>\nfun bad(value: Producer<in String>) = value",
        "fun f(a: Int): String = a",
        "class Box<T>\nfun <T> bad(x: Box<String>): Box<T> = x",
        "fun f(): String = null",
        "val x: String = null",
        "fun f(x: String): String = x\nfun g(): String = f(null)",
        "fun f() { var x: String = \"\"; x = null }",
        "fun f(): String { return 1 }",
        "fun f(): Int { val x = 1; x = 2; return x }",
        "fun f(x: Int): String { val y: String = x; return y }",
        "val x: String = 1",
        "fun f() { var x: String = \"\"; x = 1 }",
        "fun f(x: Int): Int = x\nfun g(): Int = f()",
        "fun <T> f(x: T): T = x\nfun g(): Int = f<Int>()",
        "fun f(x: Int): Int = x\nfun g(): Int = f ()",
        "fun f(x: Int): Int = x\nfun g(): Int = f(1, 2)",
        "fun f(x: Int): Int = x\nfun g(): Int = f(\"no\")",
        "fun f(): Array<String> = arrayOf()",
        "fun <T> f(x: T): T = x\nfun g(): Int = f(1, 2)",
        "suspend fun <T> f(x: T): T = x\nsuspend fun g(): Int = f(1, 2)",
        "inline fun <reified T> f(x: T): T = x\nfun g(): Int = f(1, 2)",
        "fun <T : Any> f(x: T): T = x\nfun g(): Int = f(1, 2)",
        "fun <T> f(x: T & Any): T & Any = x\nfun g() { f(null) }",
        "class C<T>(val x: T & Any)\nfun g() { C(null) }",
        "class C<T>(val x: T & Any)\nfun g() { C(x = null) }",
        "class C<T : CharSequence?>(val x: T)\nfun g() { C(null).x.length }",
        "val String.first: Char get() = 'x'\nfun bad(s: String?): Char = s.first",
        "class PairBox<T>(val a: T, val b: T)\nclass Host { val String.pair get() = PairBox(\"x\", null); fun bad(): Int = \"\".pair.b.length }",
        "class C<T : Number>(val a: T, val b: T)\nfun f() = C(1, \"bad\")",
        "class C<T>(val consume: (T) -> Unit)\nfun bad() { val consumeString: (String) -> Unit = { }; val c = C(consumeString); c.consume(1) }",
        "class C<T>(val consume: ((T) -> Unit)?)\nfun bad() { val consumeString: (String) -> Unit = { }; val c = C(consumeString); c.consume!!(1) }",
        "fun <T> inferred(x: T) = x\nfun g(): Int = inferred(1, 2)",
        // A nested call's input solution `Any` is evidence: `listOf(x as Any)` is `List<Any>`, not
        // a `List<String>` the parameter could complete it to.
        "fun f(xs: List<String>) {}\nfun g(x: Any) { f(listOf(x as Any)) }",
        // A type test of a cast proves only that its operand is not null, never the tested type.
        "open class A\nclass B : A() { val x = 1 }\nfun f(a: A): Int { if ((a as Any) is B) return a.x; return 0 }",
    ];
    assert_error_parity(&cases);
}

/// A type parameter annotated `@OnlyInputTypes` must be solved to a type one input already has:
/// stdlib's `Iterable<T>.contains(T)` rejects a mismatched element instead of widening to `Any?`.
#[test]
fn only_input_types_errors_match_kotlinc_exactly() {
    let cases = [
        "fun f(l: List<Int>) = l.contains(\"a\")",
        "class Inv<T>\nfun f(l: List<Inv<Int>>, x: Inv<Number>) = l.contains(x)",
        "class Inv<T>\nfun f(l: List<Inv<Number>>, x: Inv<Number>) = l.contains(x)",
        "class Out<out T>\nfun f(l: List<Out<Int>>, x: Out<Number>) = l.contains(x)",
        "fun f(l: List<Int>, x: Any) = l.contains(x)",
        "fun f(l: List<String?>) = l.contains(null)",
        "fun f(a: java.util.ArrayList<String>) { a.contains(1) }",
        "import java.util.concurrent.*\nval concurrent: ConcurrentMap<String, Int> = null!!\nval concurrentHash: ConcurrentHashMap<String, Int> = null!!\nfun foo() {\n    concurrent.remove(\"\", 1)\n    concurrent.remove(\"\", \"\")\n    concurrentHash.remove(\"\", 1)\n    concurrentHash.remove(\"\", \"\")\n    concurrent.remove(null, 1)\n    concurrent.remove(null, null)\n    concurrentHash.remove(null, 1)\n    concurrentHash.remove(null, null)\n}",
        "@Suppress(\"INVISIBLE_MEMBER\", \"INVISIBLE_REFERENCE\")\nfun <@kotlin.internal.OnlyInputTypes T> Iterable<T>.contains1(element: T): Boolean = true\nclass Inv<T>\nfun f(l: List<Inv<Int>>, y: Inv<Number>) { l.contains1(y) }",
        "@Suppress(\"INVISIBLE_MEMBER\", \"INVISIBLE_REFERENCE\")\nfun <@kotlin.internal.OnlyInputTypes T> same(a: T, b: T) {}\nopen class A\nclass B : A()\nclass C : A()\nfun f(b: B, c: C) { same(b, c) }",
    ];
    assert_error_parity(&cases);
}
