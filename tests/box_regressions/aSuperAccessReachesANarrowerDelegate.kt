// A class delegating a generic interface to a narrower object supplies its members with the narrower
// types. A subclass reaches those through `super`, directly or through further superclasses.
interface Channel<E> {
    var last: E
    fun send(element: E): E
    fun echo(element: E): E = element
    fun count(): Int
    fun <T : Int?> maybe(element: T): T
    fun <T : Int> sure(element: T): T
    fun <T : Int> perhaps(element: T?): T?
    fun <T : Number?> number(element: T): T
}

open class Store<E>(override var last: E) : Channel<E> {
    override fun send(element: E): E = element
    override fun count(): Int = 3
    override fun <T : Int?> maybe(element: T): T = element
    override fun <T : Int> sure(element: T): T = element
    override fun <T : Int> perhaps(element: T?): T? = element
    override fun <T : Number?> number(element: T): T = element
}

class IntStore : Store<Int>(5) {
    override fun send(element: Int): Int = element * 100000
    override fun echo(element: Int): Int = element + 1
}

open class Ints(channel: Channel<Int>) : Channel<Int> by channel

open class Texts(channel: Channel<String>) : Channel<String> by channel

OPTIONAL_JVM_INLINE_ANNOTATION
value class Meters(val value: Int)

open class Lengths(channel: Channel<Meters>) : Channel<Meters> by channel

open class Unsigned(channel: Channel<UInt>) : Channel<UInt> by channel

open class Same<E>(channel: Channel<E>) : Channel<E> by channel

open class MoreInts(channel: Channel<Int>) : Ints(channel)

class OverInts(channel: Channel<Int>) : MoreInts(channel) {
    override var last: Int
        get() = super.last + 1
        set(value) {
            super.last = value * 2
        }

    override fun send(element: Int): Int = super.send(element) + 1
    override fun echo(element: Int): Int = super.echo(element) + 1
    override fun count(): Int = super.count() + 1
    override fun <T : Int?> maybe(element: T): T = super.maybe(element)
    override fun <T : Int> sure(element: T): T = super.sure(element)
    override fun <T : Int> perhaps(element: T?): T? = super.perhaps(element)
    override fun <T : Number?> number(element: T): T = super.number(element)

    inner class Inner {
        fun outer(): Int = super@OverInts.send(1) + super@OverInts.last
    }
}

class OverTexts(channel: Channel<String>) : Texts(channel) {
    override fun send(element: String): String = super.send(element) + super.last
}

class OverLengths(channel: Channel<Meters>) : Lengths(channel) {
    override fun send(element: Meters): Meters = Meters(super.send(element).value + super.last.value)
}

class OverUnsigned(channel: Channel<UInt>) : Unsigned(channel) {
    override var last: UInt
        get() = super.last + 1u
        set(value) {
            super.last = value + 1u
        }

    override fun send(element: UInt): UInt = super.send(element) + super.last
}

class OverSame<E>(channel: Channel<E>) : Same<E>(channel) {
    override fun send(element: E): E = super.send(element)
}

fun box(): String {
    val ints: Channel<Int> = OverInts(IntStore())
    ints.last = 300000
    val answers = "${ints.last} ${ints.send(7)} ${ints.echo(7)} ${ints.count()} ${(ints as OverInts).Inner().outer()}"
    if (answers != "600001 700001 9 4 700000") return "ints: $answers"
    val bounded = "${ints.maybe<Int?>(null)} ${ints.maybe(3)} ${ints.sure(4)} ${ints.perhaps<Int>(null)} " +
        "${ints.perhaps(5)} ${ints.number<Int?>(null)} ${ints.number(2.5)}"
    if (bounded != "null 3 4 null 5 null 2.5") return "bounded: $bounded"
    val texts: Channel<String> = OverTexts(Store("b"))
    if (texts.send("a") != "ab") return "texts: ${texts.send("a")}"
    val lengths: Channel<Meters> = OverLengths(Store(Meters(2)))
    if (lengths.send(Meters(3)) != Meters(5)) return "lengths: ${lengths.send(Meters(3))}"
    val unsigned: Channel<UInt> = OverUnsigned(Store(1u))
    unsigned.last = 4294967290u
    val counted = "${unsigned.last} ${unsigned.send(2u)} ${unsigned.echo(3u)}"
    if (counted != "4294967292 4294967293 3") return "unsigned: $counted"
    val same: Channel<Int> = OverSame(Store(1))
    return if (same.send(8) == 8) "OK" else "same: ${same.send(8)}"
}
