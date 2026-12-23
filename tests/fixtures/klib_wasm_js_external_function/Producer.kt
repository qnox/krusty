package fixture.host

external fun hostSum(left: Int, right: Int): Int

external fun hostGreet(name: String): String

@JsName("hostRenamedFlip")
external fun renamedFlip(flag: Boolean): Boolean

external fun hostRecord(message: String)

external fun hostNarrow(): Byte

external interface Counter {
    fun total(): Int
}

external fun hostCounter(start: Int): Counter

fun sum(): Int = hostSum(3, 4)

fun greeting(): String = hostGreet("krusty")

fun flipped(): Boolean = renamedFlip(true)

fun recorded() {
    hostRecord("first")
    hostRecord("second")
}

fun narrow(): Int = hostNarrow().toInt()

fun counted(): Int = hostCounter(40).total()

fun counterAsAny(): Any = hostCounter(40)

external fun hostRun(task: () -> Unit)

external fun hostMap(value: Int, transform: (Int) -> Int): Int

external fun hostDescribe(flag: Boolean, name: String, render: (Boolean, String) -> String): String

external fun hostMaybe(task: (() -> Unit)?)

fun ran(): Int {
    var total = 0
    hostRun { total += 5 }
    hostRun { total += 6 }
    return total
}

fun mapped(): Int {
    val offset = 100
    return hostMap(4) { it * 2 + offset }
}

fun described(): String = hostDescribe(true, "kotlin") { flag, name -> "$name:$flag" }

fun absent(): Boolean {
    hostMaybe(null)
    return true
}

external fun hostChar(code: Char): Char

external fun hostLong(value: Long): Long

external fun hostUnsigned(byte: UByte, short: UShort, int: UInt, long: ULong): UInt

external fun hostWide(visit: (Char, Long, UInt, ULong) -> Long): ULong

fun chars(): Char = hostChar('a')

fun longs(): Long = hostLong(5_000_000_000L)

fun unsigned(): UInt = hostUnsigned(250u, 65000u, 4_000_000_000u, 18_446_744_073_709_551_615uL)

fun wide(): ULong = hostWide { c, l, u, ul -> if (c == 'B' && l == 1L && u == 4_000_000_000u && ul == 18_446_744_073_709_551_615uL) -1L else 0L }

private external fun hostPrivateAdd(left: Int, right: Int): Int

private external fun hostPrivateTick(handler: () -> Unit, delay: Int)

fun privateSum(): Int = hostPrivateAdd(20, 22)

fun privateTick(): Int {
    var ticks = 0
    hostPrivateTick({ ticks += 3 }, 1)
    return ticks
}

external fun hostMaybeInt(value: Int?): Int?

external fun hostMaybeBoolean(value: Boolean?): Boolean?

external fun hostMaybeLong(value: Long?): Long?

external fun hostMaybeChar(value: Char?): Char?

external fun hostMaybeUnsigned(value: UInt?): UInt?

external fun hostNullableCallback(visit: (Int?, Boolean?) -> Long?): Int

fun nullableScalars(): Boolean =
    hostMaybeInt(4) == 5 && hostMaybeInt(null) == null &&
        hostMaybeBoolean(true) == false && hostMaybeBoolean(null) == null &&
        hostMaybeLong(5L) == 6L && hostMaybeLong(null) == null &&
        hostMaybeChar('a') == 'b' && hostMaybeChar(null) == null &&
        hostMaybeUnsigned(4_000_000_000u) == 4_000_000_001u && hostMaybeUnsigned(null) == null

fun nullableCallback(): Int =
    hostNullableCallback { number, flag -> if (number == null) (if (flag == true) 7L else null) else number.toLong() * 2 }

external fun hostReferences(visit: (Counter, Counter?) -> Counter?): Int

fun referenceCallback(): Int = hostReferences { first, second -> if (second == null) null else first }

external fun hostCompose(transform: ((Int) -> Int) -> (Int) -> Int): Int

fun composed(): Int = hostCompose { inner -> { value -> inner(value) * 2 } }

fun hostFunctionText(): String {
    var text = ""
    hostCompose { inner ->
        text = inner.toString().substringBefore('@')
        inner
    }
    return text
}

external fun hostFactory(visit: (() -> (() -> Int)) -> Int): Int

fun factory(): Int = hostFactory { make -> make()() + 1 }

external fun hostNarrowCallback(visit: (Byte, Short) -> Int): Int

fun narrowCallback(): Int = hostNarrowCallback { byte, short -> byte * 1000 + short }

external fun hostFunctionResult(): () -> Int

fun functionResult(): Int = hostFunctionResult()()

fun castCounter(): Int {
    val any: Any = hostCounter(40)
    return (any as Counter).total()
}

fun bridgedCounter(): Int {
    val total: (Counter) -> Int = { counter -> counter.total() }
    return total(hostCounter(40))
}
