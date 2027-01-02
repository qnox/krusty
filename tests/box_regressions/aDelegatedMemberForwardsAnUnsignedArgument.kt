// A class delegating `Channel<UInt>` hands its unsigned arguments to members that take a type
// parameter, so the delegate receives a `UInt` and not the number that carries it.

interface Channel<E> {
    var last: E
    fun send(element: E): E
    fun E.next(count: Int): E
    var E.kept: E
    fun same(left: E, right: Any?): Boolean = left == right
    val E.itself: Any? get() = this
}

class Bytes(override var last: UByte) : Channel<UByte> {
    override fun send(element: UByte): UByte = (element + 1u).toUByte()
    override fun UByte.next(count: Int): UByte = (this + count.toUInt()).toUByte()
    override var UByte.kept: UByte
        get() = this
        set(value) {
            last = value
        }
}

class Shorts(override var last: UShort) : Channel<UShort> {
    override fun send(element: UShort): UShort = (element + 1u).toUShort()
    override fun UShort.next(count: Int): UShort = (this + count.toUInt()).toUShort()
    override var UShort.kept: UShort
        get() = this
        set(value) {
            last = value
        }
}

class Ints(override var last: UInt) : Channel<UInt> {
    override fun send(element: UInt): UInt = element + 1u
    override fun UInt.next(count: Int): UInt = this + count.toUInt()
    override var UInt.kept: UInt
        get() = this
        set(value) {
            last = value
        }
}

class Longs(override var last: ULong) : Channel<ULong> {
    override fun send(element: ULong): ULong = element + 1u
    override fun ULong.next(count: Int): ULong = this + count.toULong()
    override var ULong.kept: ULong
        get() = this
        set(value) {
            last = value
        }
}

class Stored<E>(override var last: E) : Channel<E> {
    override fun send(element: E): E {
        last = element
        return last
    }

    override fun E.next(count: Int): E = this
    override var E.kept: E
        get() = this
        set(value) {
            last = value
        }
}

class OverBytes(channel: Channel<UByte>) : Channel<UByte> by channel
class OverShorts(channel: Channel<UShort>) : Channel<UShort> by channel
class OverInts(channel: Channel<UInt>) : Channel<UInt> by channel
class OverLongs(channel: Channel<ULong>) : Channel<ULong> by channel
class OverMaybe(channel: Channel<UInt?>) : Channel<UInt?> by channel
class OverComparable(value: Comparable<UInt>) : Comparable<UInt> by value

fun box(): String {
    val bytes = OverBytes(Bytes(250u))
    bytes.last = 251u
    val nextBytes = with(bytes) { last.next(2) }
    val overBytes = "${bytes.send(255u)} ${bytes.last} $nextBytes ${bytes.same(3u, 3.toUByte())}"
    if (overBytes != "0 251 253 true") return "bytes: $overBytes"
    if (with(bytes) { 3.toUByte().itself } != 3.toUByte()) return "itself: bytes"
    with(bytes) { last.kept = 9u }
    val kept = with(bytes) { 8.toUByte().kept }
    if ("${bytes.last} $kept" != "9 8") return "kept: ${bytes.last}"
    val shorts = OverShorts(Shorts(1u))
    shorts.last = 65534u
    val nextShorts = with(shorts) { last.next(1) }
    val overShorts = "${shorts.send(65535u)} ${shorts.last} $nextShorts ${shorts.same(3u, 3)}"
    if (overShorts != "0 65534 65535 false") return "shorts: $overShorts"
    if (with(shorts) { 3.toUShort().itself } != 3.toUShort()) return "itself: shorts"
    val ints = OverInts(Ints(1u))
    ints.last = 4294967290u
    val nextInts = with(ints) { last.next(2) }
    val overInts = "${ints.send(4294967295u)} ${ints.last} $nextInts ${ints.same(3u, 3u)}"
    if (overInts != "0 4294967290 4294967292 true") return "ints: $overInts"
    if (with(ints) { 3u.itself } != 3u) return "itself: ints"
    val longs = OverLongs(Longs(1u))
    longs.last = 18446744073709551610u
    val nextLongs = with(longs) { last.next(3) }
    val overLongs = "${longs.send(1u)} ${longs.last} $nextLongs ${longs.same(3u, 3uL)}"
    if (overLongs != "2 18446744073709551610 18446744073709551613 true") return "longs: $overLongs"
    if (with(longs) { 3uL.itself } != 3uL) return "itself: longs"
    val maybe = OverMaybe(Stored(null))
    val overMaybe = "${maybe.last} ${maybe.send(4294967295u)} ${maybe.last} ${maybe.send(null)}"
    if (overMaybe != "null 4294967295 4294967295 null") return "maybe: $overMaybe"
    val comparable = OverComparable(3u)
    if (comparable.compareTo(4294967295u) >= 0 || comparable.compareTo(3u) != 0) return "comparable"
    return "OK"
}
