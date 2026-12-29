// A class, an interface or a converted lambda overrides a generic member that another file declares,
// with a type carried another way (`Int` for `T`). Code that knows only the generic declaration reads
// the value the override answers, in whichever file each declaration stands.

// FILE: declarations.kt
interface Source<T> {
    fun next(): T
    fun put(x: T): String
    var v: T
    val T.twice: T
}

abstract class Base<T> {
    abstract fun next(): T
    open fun put(x: T, n: Int): String = "base"
    abstract var v: T
}

abstract class Joined<T, U> {
    abstract fun join(x: T, y: U): String
}

interface Named<T> {
    fun name(x: T): String
    fun first(): T
    var last: T
}

fun interface Step<T> {
    fun step(x: T): T
}

fun <T> read(source: Source<T>): T = source.next()
fun <T> readBase(base: Base<T>): T = base.next()
fun <T, U> joinOf(joined: Joined<T, U>, x: T, y: U): String = joined.join(x, y)
fun <T> nameOf(named: Named<T>, x: T): String {
    named.last = x
    return named.name(x) + named.first() + named.last
}
fun <T> twiceStep(step: Step<T>, x: T): T = step.step(step.step(x))

// FILE: overrides.kt
var stored = 0

open class Ints : Source<Int> {
    override fun next(): Int = 41
    override fun put(x: Int): String = "int " + (x + 1)
    override var v: Int = 1
    override val Int.twice: Int get() = this * 2
}

open class IntBase : Base<Int>() {
    override fun next(): Int = 42
    override fun put(x: Int, n: Int): String = "base " + (x + n)
    override var v: Int = 2
}

open class HalfInts<T> : Joined<T, Int>() {
    override fun join(x: T, y: Int): String = "half " + (y + 1)
}

fun <T> joinHalf(half: HalfInts<T>, x: T): String = half.join(x, 2)

interface IntNamed : Named<Int> {
    override fun name(x: Int): String = "named " + (x + 1) + " "
    override fun first(): Int = 7
    override var last: Int
        get() = 8
        set(value) {
            stored += value
        }
}

class NamedHere : IntNamed

fun interface IntStep : Step<Int> {
    override fun step(x: Int): Int
}

fun interface IntNamedStep : IntNamed {
    fun go(): Int
}

// FILE: main.kt
class MoreInts : Ints() {
    override fun next(): Int = 43
}

class MoreBase : IntBase() {
    override fun next(): Int = 44
}

// One override narrows two inherited signatures, each a bridge of its own.
open class BothInts : HalfInts<Int>() {
    override fun join(x: Int, y: Int): String = "both " + (x + y)
}

class LongInts : Source<Long> {
    override fun next(): Long = 1L shl 40
    override fun put(x: Long): String = "long " + (x + 1)
    override var v: Long = 1L
    override val Long.twice: Long get() = this * 2
}

class NamedThere : IntNamed

fun box(): String {
    val ints = StringBuilder()
    for (source in listOf<Source<Int>>(Ints(), MoreInts())) {
        source.v = 5
        ints.append(read(source)).append(source.put(1)).append(source.v)
        with(source) { ints.append(4.twice) }
        ints.append(";")
    }
    if (ints.toString() != "41int 258;43int 258;") return "source: $ints"

    val bases = StringBuilder()
    for (base in listOf<Base<Int>>(IntBase(), MoreBase())) {
        base.v = 6
        bases.append(readBase(base)).append(base.put(1, 2)).append(base.v).append(";")
    }
    if (bases.toString() != "42base 36;44base 36;") return "base: $bases"

    val half = HalfInts<String>()
    if (joinOf(half, "", 1) + joinHalf(half, "") != "half 2half 3") return "half"
    val both = BothInts()
    if (joinOf(both, 3, 1) + joinHalf(both, 3) + both.join(3, 3) != "both 4both 5both 6") return "both"

    if (read(LongInts()) != 1L shl 40) return "long"
    val here = nameOf(NamedHere(), 1)
    if (here != "named 2 78") return "named here: $here"
    val there = nameOf(NamedThere(), 1)
    if (there != "named 2 78") return "named there: $there"
    if (nameOf(IntNamedStep { 1 }, 1) != "named 2 78") return "named step"
    if (stored != 3) return "stored: $stored"
    if (twiceStep(IntStep { it + 3 }, 1) != 7) return "step"
    if (twiceStep(Step<Int> { it * 3 }, 1) != 9) return "generic step"
    return "OK"
}
