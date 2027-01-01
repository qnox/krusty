// WITH_STDLIB
fun interface Mapper<A, B> {
    fun map(a: A): B
}

typealias Lengths = Mapper<String, Int>

typealias FromInt<K> = Mapper<Int, K>

typealias Same<E> = Mapper<E, E>

typealias Sizes<E> = Mapper<List<E>, E>

fun inferred() = Lengths { it.length }.map("abc")

fun written() = FromInt<Long> { it.toLong() }.map(2)

fun open() = FromInt { "s" + it }

fun same() = Same<String> { it + "!" }

class Holder<A>(val measure: (A) -> Int)

typealias TextHolder = Holder<String>

fun held() = TextHolder { it.length }

fun box(): String {
    if (inferred() != 3) return "fail 1: ${inferred()}"
    if (written() != 2L) return "fail 2: ${written()}"
    if (Lengths { it.length }.map("ab") != 2) return "fail 3"
    val open = FromInt { "s" + it }.map(1)
    if (open.length != 2) return "fail 4: $open"
    val same = Same<String> { it + "!" }.map("x")
    if (same != "x!") return "fail 5: $same"
    val nested = Sizes { list: List<Int> -> list.size }.map(listOf(1, 2))
    if (nested.plus(1) != 3) return "fail 6: $nested"
    val expected: Mapper<Int, CharSequence> = FromInt { "v" + it }
    if (expected.map(7).length != 2) return "fail 7"
    if (open().map(3).length != 2) return "fail 8"
    if (same().map("y") != "y!") return "fail 9"
    if (held().measure("four") != 4) return "fail 10"
    if (TextHolder { it.length }.measure("ab") != 2) return "fail 11"
    if (numbered().get() + 1 != 8) return "fail 12"
    return "OK"
}

fun interface Numbered<T : Number> {
    fun get(): T
}

typealias Numbers<E> = Numbered<E>

fun numbered() = Numbers { 7 }
