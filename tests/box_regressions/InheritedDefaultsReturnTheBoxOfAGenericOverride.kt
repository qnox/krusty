// WITH_STDLIB
// WORKS_WHEN_VALUE_CLASS
// An interface default whose scalar result overrides a generic one returns the box on the JVM. A
// class, a value class, a sub-interface and an object made from a lambda inherit that default: what
// each writes for it names the box.

interface Named<T> {
    fun first(): T
    val last: T
    var stored: T
    fun plain(): Int = 1
    fun same(x: T): T = x
}

interface IntNamed : Named<Int> {
    override fun first(): Int = 7
    override val last: Int get() = 8
    override var stored: Int
        get() = kept
        set(value) {
            kept = value
        }
}

var kept = 0

interface Mid : IntNamed

class NamedHere : IntNamed

fun interface HereStep : IntNamed {
    fun go(): Int
}

fun <T> read(named: Named<T>, x: T): String {
    named.stored = x
    return "${named.first()} ${named.last} ${named.stored} ${named.plain()} ${named.same(x)}"
}

class NamedThere : IntNamed

class NamedMid : Mid

open class NamedBase : Mid

class NamedDerived : NamedBase() {
    override fun first(): Int = super.first() + 1
    override val last: Int get() = super.last + 1
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped(val text: String) : IntNamed

fun interface ThereStep : Mid {
    fun go(): Int
}

enum class Entry : IntNamed { ONE }

object Single : Mid

interface Longs : Named<Long> {
    override fun first(): Long = 1L shl 40
    override val last: Long get() = 9L
}

class LongHere : Longs {
    override var stored: Long = 0L
}

fun direct(named: IntNamed): Int {
    named.stored = 5
    return named.first() + named.last + named.stored + named.plain() + named.same(1)
}

fun box(): String {
    val wrapped = Wrapped("w")
    val all = listOf(
        NamedHere(), HereStep { 1 }, NamedThere(), NamedMid(), NamedBase(), wrapped,
        ThereStep { 2 }, Entry.ONE, Single, object : Mid {},
    )
    for ((index, named) in all.withIndex()) {
        val text = read(named, index)
        if (text != "7 8 $index 1 $index") return "read $index: $text"
        if (direct(named) != 22) return "direct $index: ${direct(named)}"
    }
    val derived = NamedDerived()
    if (read(derived, 3) != "8 9 3 1 3") return "derived: " + read(derived, 3)
    if (derived.first() + derived.last != 17) return "derived direct"
    if (NamedThere().first() + NamedThere().last != 15) return "there"
    if (wrapped.first() + wrapped.last + wrapped.plain() != 16) return "wrapped"
    if (ThereStep { 2 }.first() + HereStep { 1 }.last != 15) return "steps"
    val long = LongHere()
    if (read(long, 4L) != "${1L shl 40} 9 4 1 4") return "long: " + read(long, 4L)
    if (long.first() + long.last != (1L shl 40) + 9L) return "long direct"
    return "OK"
}
