// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `javaClass` is the JVM's `java.lang.Class` of a value.
// WITH_STDLIB

var log = ""

fun next(): Int {
    log += "n"
    return 1
}

var total = 2L

class Sample(val count: Int, val letter: Char)

class Held<T>(val value: T)

fun <T> same(value: T): T = value

fun erased(list: List<Int>, held: Held<Long>, array: Array<Char>, maybe: Int?) =
    listOf(
        list[0].javaClass.name,
        same(1).javaClass.name,
        held.value.javaClass.name,
        array[0].javaClass.name,
        (maybe ?: 0).javaClass.name,
    ).joinToString()

fun <T : Any> generic(value: T) = value.javaClass.name

fun names(sample: Sample?, nullable: Int?, any: Any, unsigned: UInt, ints: IntArray): String {
    val all = listOf(
        1.javaClass.name,
        next().javaClass.name,
        total.javaClass.name,
        sample!!.count.javaClass.name,
        sample.letter.javaClass.name,
        (ints[0] + 1).javaClass.name,
        ints.isEmpty().javaClass.name,
        1.5.javaClass.name,
        1.5f.javaClass.name,
        1.toShort().javaClass.name,
        1.toByte().javaClass.name,
        nullable?.javaClass?.name,
        nullable!!.javaClass.name,
        if (any is Int) any.javaClass.name else "",
        generic(1),
        unsigned.javaClass.name,
    )
    return all.joinToString()
}

fun taken(value: Int) = value

fun <T : Int> bounded(value: T) = value.javaClass.name

fun <T : Int> asserted(value: T?) = value!!.javaClass.name

fun <T : Char> copied(value: T): String {
    val copy = value
    return copy.javaClass.name
}

fun <T : Int> element(values: Array<T>) = values[0].javaClass.name

class Bounded<T : Long>(val value: T) {
    val name get() = value.javaClass.name
}

inline fun <T> inlined(value: T): T = value

fun carried(start: Int): String {
    var k = start
    val also = k.also { k++ }.javaClass.name
    val apply = k.apply { }.javaClass.name
    val inlined = inlined(k).javaClass.name
    val cast = (k as Any as Int).javaClass.name
    val taken = taken(k).javaClass.name
    val branch = (if (k > 0) same(k) else 0).javaClass.name
    val tried = try { k.also { } } finally { }.javaClass.name
    return "$also, $apply, $inlined, $cast, $taken, $branch, $tried"
}

fun converted(k: Int, c: Char, l: Long, d: Double, b: Byte, u: UInt): String {
    val a1 = k.toLong().javaClass.name
    val a2 = c.code.javaClass.name
    val a3 = l.toInt().javaClass.name
    val a4 = d.toFloat().javaClass.name
    val a5 = k.toByte().javaClass.name
    val a6 = k.toChar()::class.java.name
    val a7 = b.toShort()::class.java.name
    val a8 = b.toInt().javaClass.name
    val a9 = (c + 1).javaClass.name
    val a10 = k.toUInt().javaClass.name
    val a11 = u.toInt().javaClass.name
    val a12 = u.toULong().javaClass.name
    val a13 = k.toLong().toInt().toByte().javaClass.name
    return "$a1, $a2, $a3, $a4, $a5, $a6, $a7, $a8, $a9, $a10, $a11, $a12, $a13"
}

fun nothingToReturn() {}

fun units(list: MutableList<Int>, flag: Boolean): String {
    val a1 = println().javaClass.name
    val a2 = list.clear().javaClass.name
    val a3 = (if (flag) println() else nothingToReturn()).javaClass.name
    return "$a1, $a2, $a3"
}

fun box(): String {
    val actual = names(Sample(1, 'c'), 1, 1, 1u, intArrayOf(1))
    val expected =
        "int, int, long, int, char, int, boolean, double, float, short, byte, " +
            "java.lang.Integer, java.lang.Integer, java.lang.Integer, java.lang.Integer, " +
            "kotlin.UInt"
    if (actual != expected) return actual
    val generics = erased(listOf(1), Held(1L), arrayOf('c'), null)
    if (generics != "java.lang.Integer, java.lang.Integer, java.lang.Long, java.lang.Character, int") {
        return generics
    }
    val bounds = listOf(bounded(3), asserted<Int>(3), copied('a'), element(arrayOf(1)), Bounded(1L).name)
        .joinToString()
    if (bounds != "int, java.lang.Integer, char, java.lang.Integer, long") return bounds
    val values = carried(2)
    val boxed = "java.lang.Integer, ".repeat(4)
    if (values != boxed + "int, int, int") return values
    val conversions = converted(66, 'x', 5L, 1.5, 1, 3u)
    if (conversions != "long, int, int, float, byte, char, short, int, char, " +
        "kotlin.UInt, int, kotlin.ULong, byte"
    ) {
        return conversions
    }
    val unitNames = units(mutableListOf(1), true)
    if (unitNames != "kotlin.Unit, kotlin.Unit, kotlin.Unit") return unitNames
    return if (log == "n") "OK" else log
}
