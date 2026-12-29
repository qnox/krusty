fun int(value: Int): Int = value
fun long(value: Long): Long = value
fun double(value: Double): Double = value
fun yes(): Boolean = true

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tag(val number: Int)
data class Record(val number: Int)
class Holder(var value: Any)

inline fun compared(left: Any, right: Any): Boolean = left === right

fun twoVariables(): Boolean {
    val one: Any = int(1000)
    val other: Any = int(1000)
    return one === other
}

fun throughOtherVariables(): Boolean {
    val one: Any = int(1000)
    val same: Any = one
    val other: Comparable<Int> = int(1000)
    return compared(same, other)
}

fun merged(): Boolean {
    val one: Any = if (yes()) int(1000) else int(2000)
    val other: Any = try { int(1000) } catch (failure: Exception) { int(1) }
    return (if (yes()) one else other) === other
}

fun assignedInLoop(): Boolean {
    var one: Any = int(1)
    var round = 0
    while (round < 2) {
        one = int(1000)
        round++
    }
    val other: Any = int(1000)
    return one === other
}

fun referenceBeforeAndAfter(): Boolean {
    var one: Any = "before"
    one = int(1000)
    val other: Any = int(1000)
    val same = one === other
    one = "after"
    return same
}

fun smartCast(parameter: Any): Boolean {
    val one: Any = int(1000)
    return parameter is Int && parameter === one
}

fun valueClass(): Boolean {
    val one: Any = Tag(int(1000))
    val other: Any = Tag(int(1000))
    return one === other
}

fun notANumber(): Boolean {
    val one: Any = double(Double.NaN)
    val other: Any = double(Double.NaN)
    return one === other
}

fun <T : Int> bounded(first: T, second: T): Boolean {
    val one: Any = first
    val other: Any = second
    return one === other
}

fun different(): Boolean {
    val one: Any = int(1000)
    val other: Any = int(1000)
    return one !== other
}

fun sometimesReference(): Boolean {
    var one: Any = "text"
    if (yes()) one = int(1000)
    val other: Any = int(1000)
    return one === other
}

fun sometimesAnotherType(): Boolean {
    val one: Any = if (yes()) int(1000) else long(1000)
    val other: Any = int(1000)
    return one === other
}

fun referenceOnTheNextRound(): Boolean {
    var one: Any = int(1000)
    val other: Any = int(1000)
    var same = false
    var round = 0
    while (round < 2) {
        if (round == 0) same = one === other
        if (round == 1) one = "text"
        round++
    }
    return same
}

fun writtenCast(): Boolean {
    val one: Any = int(1000) as Any
    val other: Any = int(1000)
    return one === other
}

fun parameter(one: Any): Boolean {
    val other: Any = int(1000)
    return one === other
}

fun afterNullTest(nullable: Int?): Boolean = nullable?.let {
    val one: Any = it
    val other: Any = int(1000)
    one === other
} ?: false

fun afterElvis(nullable: Int?): Boolean {
    val number: Int = nullable ?: 0
    val one: Any = number
    val other: Any = int(1000)
    return one === other
}

fun property(holder: Holder): Boolean {
    holder.value = int(1000)
    val other: Any = int(1000)
    return holder.value === other
}

fun captured(): Boolean {
    var one: Any = int(1)
    val assign = { one = int(1000) }
    assign()
    val other: Any = int(1000)
    return one === other
}

fun twoTypes(): Boolean {
    val one: Any = long(1000)
    val other: Any = int(1000)
    return one === other
}

fun twoZeros(): Boolean {
    val one: Any = double(0.0)
    val other: Any = double(-0.0)
    return one === other
}

fun dataClass(): Boolean {
    val one: Any = Record(int(1))
    val other: Any = Record(int(1))
    return one === other
}

fun box(): String {
    val byValue = listOf(
        twoVariables(), throughOtherVariables(), merged(), assignedInLoop(),
        referenceBeforeAndAfter(), smartCast(int(1000)), valueClass(), notANumber(),
        bounded(int(1000), int(1000)), afterElvis(int(1000)), !different(),
    )
    val byReference = listOf(
        sometimesReference(), sometimesAnotherType(), referenceOnTheNextRound(), writtenCast(),
        parameter(int(1000)), afterNullTest(int(1000)), property(Holder("")),
        captured(), twoTypes(), twoZeros(), dataClass(),
    )
    if (true in byReference) return "same: $byReference"
    return if (true in byValue) "numbers: $byValue" else "OK"
}
