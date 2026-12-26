// WITH_STDLIB

class Item(val key: Long, val weight: Double, val tag: Char, val small: Short, val flag: Boolean, val name: String, val bonus: Int?)

var calls = ""

fun traced(label: String, value: Int): Int {
    calls += label
    return value
}

fun sign(value: Int): Int = if (value < 0) -1 else if (value > 0) 1 else 0

fun box(): String {
    val a = Item(5L, 1.5, 'a', 3, false, "x", null)
    val b = Item(-7L, Double.NaN, 'b', -3, true, "y", 4)
    val c = Item(Long.MIN_VALUE, -0.0, 'a', 3, false, "x", 4)
    val d = Item(Long.MAX_VALUE, 0.0, 'c', 0, true, "w", 9)

    // Each builtin scalar keeps its own order.
    if (sign(compareValues(a.key, b.key)) != 1) return "fail long"
    if (sign(compareValues(c.key, d.key)) != -1) return "fail long extremes"
    if (compareValues(a.key, a.key) != 0) return "fail long equal"
    if (sign(compareValues(1, 2)) != -1) return "fail int"
    if (sign(compareValues(Int.MIN_VALUE, Int.MAX_VALUE)) != -1) return "fail int extremes"
    if (sign(compareValues(a.tag, b.tag)) != -1) return "fail char"
    if (sign(compareValues(a.small, b.small)) != 1) return "fail short"
    if (sign(compareValues(1.toByte(), (-1).toByte())) != 1) return "fail byte"
    if (sign(compareValues(a.flag, b.flag)) != -1) return "fail boolean"
    if (sign(compareValues(2.5f, 1.5f)) != 1) return "fail float"

    // Floating-point values keep the total order of `compareTo`, not the one of `<`.
    if (sign(compareValues(a.weight, b.weight)) != -1) return "fail NaN is greatest"
    if (compareValues(b.weight, Double.NaN) != 0) return "fail NaN equals NaN"
    if (sign(compareValues(c.weight, d.weight)) != -1) return "fail -0.0 before 0.0"
    if (sign(compareValues(Float.NaN, Float.POSITIVE_INFINITY)) != 1) return "fail float NaN"
    if (sign(compareValues(0.0f, -0.0f)) != 1) return "fail float zeros"

    // Operands run once each, left before right.
    if (sign(compareValues(traced("l", 3), traced("r", 2))) != 1) return "fail traced"
    if (calls != "lr") return "fail order $calls"

    // `null` comes first, and a nullable scalar is not a scalar.
    if (sign(compareValues(a.bonus, b.bonus)) != -1) return "fail null first"
    if (sign(compareValues(b.bonus, a.bonus)) != 1) return "fail null last"
    if (compareValues(a.bonus, null) != 0) return "fail both null"
    if (compareValues(b.bonus, c.bonus) != 0) return "fail nullable equal"
    if (sign(compareValues(b.bonus, d.bonus)) != -1) return "fail nullable"
    val boxed: Comparable<*> = 7
    if (sign(compareValues(boxed, 9)) != -1) return "fail boxed"

    // Other comparable values keep the declaration's own answer.
    if (sign(compareValues(a.name, b.name)) != -1) return "fail string"
    if (sign(compareValues(4u, 3000000000u)) != -1) return "fail unsigned"

    // The same through the selector comparators, where the selector's result is boxed.
    val items = listOf(a, b, c, d)
    if (items.sortedWith(compareBy { it.key }).map { it.key } != listOf(Long.MIN_VALUE, -7L, 5L, Long.MAX_VALUE)) return "fail compareBy long"
    if (items.sortedBy { it.weight }.map { it.weight.toString() } != listOf("-0.0", "0.0", "1.5", "NaN")) return "fail sortedBy double"
    if (items.sortedByDescending { it.small }.map { it.small.toInt() } != listOf(3, 3, 0, -3)) return "fail sortedByDescending"
    if (items.maxByOrNull { it.tag }!!.tag != 'c') return "fail maxBy"
    if (items.sortedWith(compareBy<Item> { it.flag }.thenBy { it.key }).map { it.key } != listOf(Long.MIN_VALUE, 5L, -7L, Long.MAX_VALUE)) return "fail thenBy"
    if (items.sortedWith(compareBy { it.bonus }).map { it.bonus } != listOf(null, 4, 4, 9)) return "fail compareBy nullable"
    if (sign(compareValuesBy(a, b) { it.key }) != 1) return "fail compareValuesBy"
    if (items.sortedWith(compareByDescending { it.key }).first().key != Long.MAX_VALUE) return "fail compareByDescending"
    return "OK"
}
