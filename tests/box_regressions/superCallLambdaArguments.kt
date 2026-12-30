// WITH_STDLIB
// A `super` call's lambda takes its parameters from the member it calls: an implicit `it`, a
// receiver, and a result that infers the member's type parameter.
open class Base {
    open fun apply1(f: (Int) -> Int): Int = f(1)

    open fun <R> map(f: (Int) -> R): R = f(2)

    open fun build(f: StringBuilder.() -> Unit): String = StringBuilder().apply(f).toString()

    open fun pick(f: (Int) -> Int): Int = f(3)

    open fun pick(s: String): Int = s.length
}

interface Shape {
    fun scaled(f: (Int) -> Int): Int = f(5)
}

class Derived : Base(), Shape {
    override fun apply1(f: (Int) -> Int): Int = super.apply1 { it * 2 }

    override fun <R> map(f: (Int) -> R): R = error("override")

    override fun build(f: StringBuilder.() -> Unit): String = "override"

    override fun scaled(f: (Int) -> Int): Int = super.scaled { it + 1 }

    fun mapped(): String = super.map { "m$it" }

    fun built(): String = super.build { append("b") }

    fun parenthesized(): Int = super.apply1({ it + 10 })

    fun picked(): Int = super.pick { it } + super.pick("ab")

    fun typed(): Int = super<Base>.apply1 { x -> x + 1 }
}

fun box(): String {
    val d = Derived()
    val got = "${d.apply1 { 0 }} ${d.mapped()} ${d.built()} ${d.scaled { 0 }} " +
        "${d.parenthesized()} ${d.picked()} ${d.typed()}"
    return if (got == "2 m2 b 6 11 5 2") "OK" else got
}
