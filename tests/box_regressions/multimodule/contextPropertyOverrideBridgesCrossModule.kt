// LANGUAGE: +ContextParameters

// MODULE: lib
// FILE: Lib.kt
abstract class Base<T, R, V> {
    context(_: T)
    abstract val String.foo: Int?

    context(_: T)
    abstract fun foo(): Int?

    context(_: T, _: V)
    abstract fun two(): Int?

    context(c: T)
    abstract var R.extVar: V
}

// MODULE: main(lib)
// FILE: main.kt
class Child : Base<String, CharSequence, Int>() {
    private var held: Int = 10

    context(_: String)
    override val String.foo: Int?
        get() = 1

    context(_: String)
    override fun foo(): Int? = 2

    context(_: String, _: Int)
    override fun two(): Int? = 3

    context(c: String)
    override var CharSequence.extVar: Int
        get() = held
        set(v) {
            held = v
        }
}

context(_: String)
fun Base<String, CharSequence, Int>.readFoo(s: String): Int? = s.foo

context(_: String)
fun Base<String, CharSequence, Int>.writeAndReadExtVar(s: String, next: Int): Int {
    val initial = s.extVar
    s.extVar = next
    return if (initial == 10) s.extVar else -1
}

context(_: String)
fun runSingleContext(base: Base<String, CharSequence, Int>): String {
    if (base.readFoo("s") != 1) return "extVal"
    if (base.foo() != 2) return "fun"
    if (base.writeAndReadExtVar("s", 20) != 20) return "extVar"
    return "OK"
}

fun box(): String {
    val base: Base<String, CharSequence, Int> = Child()
    if (context("a", 1) { base.two() } != 3) return "two"
    return context("c") { runSingleContext(base) }
}
