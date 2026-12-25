// WITH_STDLIB
// Explicit type arguments of `value<T>(...)` bind the type parameters of the `invoke` operator it
// selects, whether that operator is an extension or a member.

object Registry
inline operator fun <reified T> Registry.invoke(): String = T::class.simpleName!!

class Factory { companion object }
inline operator fun <reified T> Factory.Companion.invoke(n: Int): String = T::class.simpleName!! + n

enum class Color { Red }
inline operator fun <reified T> Color.invoke(): String = name + T::class.simpleName!!

class Holder(val key: String)
inline operator fun <reified T> Int.invoke(block: (T) -> String): String = T::class.simpleName!!
operator fun <T> Long.invoke(block: (T) -> T): Int = 1
operator fun <T, R> Char.invoke(seed: T, block: T.() -> R): R = seed.block()

fun <T> generic(x: T) = "g"<T>(x)
operator fun <T> String.invoke(x: T): String = this + x
inline operator fun <reified T> String.invoke(): String = this + T::class.simpleName!!

class Schema
operator fun <T> Schema.invoke(vararg values: T): Int = values.size

val Schema.width: Int get() = this<String>("a", "b")

class Table {
    inline operator fun <reified T> String.invoke(flag: Boolean): String = this + flag + T::class.simpleName!!
    fun column(): String = "c"<Long>(true)
}

fun inferred() = "z"<Short>()

fun box(): String {
    val a = Registry<Int>()
    if (a != "Int") return "a: $a"
    val b = Factory<Long>(1)
    if (b != "Long1") return "b: $b"
    val c = Color.Red<Byte>()
    if (c != "RedByte") return "c: $c"
    val d = Holder("k").key<String>("s")
    if (d != "ks") return "d: $d"
    val e = 1<String> { it.length.toString() }
    if (e != "String") return "e: $e"
    val f = 'c'<String, Int>("abc") { length }
    if (f != 3) return "f: $f"
    val h: Holder? = Holder("h")
    val g = h?.key<Int>(2)
    if (g != "h2") return "g: $g"
    if (generic(4) != "g4") return "generic"
    if (1L<Int> { it + 1 } != 1) return "l"
    val s: String = 'd'(2) { "n$this" }
    if (s != "n2") return "s"
    val literal = "a"<Int>()
    if (literal != "aInt") return "literal: $literal"
    val computed = ("a" + "b")<Double>()
    if (computed != "abDouble") return "computed: $computed"
    val column = Table().column()
    if (column != "ctrueLong") return "column: $column"
    val spread = Schema()<Any>(1, "x", 2L)
    if (spread != 3) return "spread: $spread"
    if (Schema().width != 2) return "width"
    if (inferred() != "zShort") return "inferred: ${inferred()}"
    return "OK"
}
