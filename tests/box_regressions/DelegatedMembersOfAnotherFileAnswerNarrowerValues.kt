// A class delegating `Channel<Int>` declares members that answer an `Int` over ones that answer a
// `T`. Another file calls them on the class itself and on a class extending it.

// FILE: declarations.kt
interface Channel<E> {
    var last: E
    val E.twice: E
    fun send(element: E): E
    fun count(): Int
}

class IntSink : Channel<Int> {
    override var last: Int = 5
    override val Int.twice: Int get() = this * 2
    override fun send(element: Int): Int = element * 100000
    override fun count(): Int = 3
}

class FlagSink : Channel<Boolean> {
    override var last: Boolean = true
    override val Boolean.twice: Boolean get() = !this
    override fun send(element: Boolean): Boolean = !element
    override fun count(): Int = 4
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Meters(val value: Int)

class MeterSink : Channel<Meters> {
    override var last: Meters = Meters(3)
    override val Meters.twice: Meters get() = Meters(value * 2)
    override fun send(element: Meters): Meters = Meters(element.value + 1)
    override fun count(): Int = 5
}

class UnsignedSink : Channel<UInt> {
    override var last: UInt = 4294967295u
    override val UInt.twice: UInt get() = this * 2u
    override fun send(element: UInt): UInt = element + 1u
    override fun count(): Int = 6
}

open class Ints(channel: Channel<Int>) : Channel<Int> by channel
class Flags(channel: Channel<Boolean>) : Channel<Boolean> by channel
class Lengths(channel: Channel<Meters>) : Channel<Meters> by channel
class MaybeLengths(channel: Channel<Meters?>) : Channel<Meters?> by channel
class Unsigned(channel: Channel<UInt>) : Channel<UInt> by channel
class Same<E>(channel: Channel<E>) : Channel<E> by channel

class MaybeMeterSink : Channel<Meters?> {
    override var last: Meters? = null
    override val Meters?.twice: Meters? get() = this
    override fun send(element: Meters?): Meters? = element
    override fun count(): Int = 7
}

fun near(ints: Ints): Int = ints.send(1) + ints.last

// FILE: main.kt
class MoreInts(channel: Channel<Int>) : Ints(channel)

fun sumOf(ints: Ints): Int {
    ints.last = 7
    return ints.send(2) + ints.last + ints.count()
}

fun sumOfMore(more: MoreInts): Int = more.send(2) + more.last

fun box(): String {
    for (ints in listOf(Ints(IntSink()), MoreInts(IntSink()))) {
        ints.last = 7
        val answers = "${ints.send(2) + 1} ${ints.last + 1} ${ints.count()} ${with(ints) { 4.twice }} ${near(ints)}"
        if (answers != "200001 8 3 8 100007") return "ints: $answers"
    }
    if (sumOf(Ints(IntSink())) != 200010) return "sum: ${sumOf(Ints(IntSink()))}"
    if (sumOfMore(MoreInts(IntSink())) != 200005) return "sum of more: ${sumOfMore(MoreInts(IntSink()))}"
    val more = MoreInts(IntSink())
    if (more.send(3) != 300000 || more.last != 5) return "more: ${more.send(3)}"
    val flags = Flags(FlagSink())
    if (flags.send(true) || !flags.last || flags.count() != 4) return "flags"
    val lengths = Lengths(MeterSink())
    lengths.last = Meters(8)
    val measured = "${lengths.send(Meters(1)).value} ${lengths.last.value} ${with(lengths) { Meters(4).twice }.value}"
    if (measured != "2 8 8" || lengths.count() != 5) return "lengths: $measured"
    val maybe = MaybeLengths(MaybeMeterSink())
    if (maybe.last != null || maybe.send(Meters(2)) != Meters(2) || maybe.send(null) != null) return "maybe"
    val unsigned = Unsigned(UnsignedSink())
    val twice = with(unsigned) { 4u.twice }
    val counted = "${unsigned.last} ${unsigned.send(1u)} $twice ${unsigned.count()}"
    if (counted != "4294967295 2 8 6") return "unsigned: $counted"
    val same = Same(IntSink())
    if (same.send(4) + same.last != 400005) return "same: ${same.send(4)}"
    return "OK"
}
