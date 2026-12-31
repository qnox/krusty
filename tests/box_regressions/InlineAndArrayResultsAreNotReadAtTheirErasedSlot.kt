// WITH_STDLIB
// An element of `Array<Int>` and the result of an expanded inline function over a value class are
// already at the call site's representation: no erased generic slot is left to read.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int)

class Slots(private val values: IntArray) {
    operator fun get(index: Int): Id = Id(values[index])
    operator fun set(index: Int, value: Id) {
        values[index] = value.raw
    }
}

fun Slots.swap(i: Int, j: Int) {
    val first = this[i].let { it }
    this[i] = this[j]
    this[j] = first
}

fun box(): String {
    val boxed = Array<Int>(3) { it * 2 }
    var sum = 0
    for (i in boxed.indices) {
        if (boxed[i] != i * 2) return "array element $i"
        sum += boxed[i]
    }
    if (sum != 6) return "sum $sum"
    val slots = Slots(intArrayOf(1, 2, 3))
    slots.swap(0, 2)
    if (slots[0].raw != 3 || slots[2].raw != 1) return "swap ${slots[0].raw} ${slots[2].raw}"
    val seen = Id(7).let { it }
    sum += seen.raw
    if (seen.raw != 7 || sum != 13) return "inline result ${seen.raw} $sum"
    return "OK"
}
