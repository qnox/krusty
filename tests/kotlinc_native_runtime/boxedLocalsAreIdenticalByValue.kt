// Kotlin promises no identity for a boxed scalar. kotlinc-native 2.4.21 tests the identity of two
// locals that hold boxes of a scalar by the scalars; 2.5.0 tests the boxes, which are different
// ones wherever a scalar was boxed again. A box that is not held in a local is tested as it is, so
// every form here keeps both operands in locals.
fun answer(identical: Boolean) = if (identical) "same" else "new"

fun readAndBoxedAgain(original: Any): String {
    val number: Int = original as Int
    val again: Any = number
    return answer(again === original)
}

fun boxedTwice(number: Int): String {
    val first: Any = number
    val second: Any = number
    return answer(first === second)
}

fun twoNumbersOfOneValue(first: Int, second: Int): String {
    val left: Any = first
    val right: Any = second
    return answer(left === right)
}

fun twoNumbersOfTwoValues(first: Int): String {
    var number = first
    val left: Any = number
    number += 1
    val right: Any = number
    return answer(left === right)
}

fun readTwice(original: Any): String {
    val first: Int = original as Int
    val second: Int = original as Int
    val left: Any = first
    val right: Any = second
    return answer(left === right)
}

fun readBoxedAndRead(original: Any): String {
    val first: Int = original as Int
    val middle: Any = first
    val second: Int = middle as Int
    val last: Any = second
    return answer(last === original)
}

fun differs(original: Any): String {
    val number: Int = original as Int
    val again: Any = number
    return if (again !== original) "differs" else "identical"
}

fun readAsLong(original: Any): String {
    val number: Long = original as Long
    val again: Any = number
    return answer(again === original)
}

fun readAsDouble(original: Any): String {
    val number: Double = original as Double
    val again: Any = number
    return answer(again === original)
}

fun box(): String = listOf(
    readAndBoxedAgain(1000),
    boxedTwice(1000),
    twoNumbersOfOneValue(1000, 1000),
    twoNumbersOfTwoValues(5),
    readTwice(1000),
    readBoxedAndRead(1000),
    differs(1000),
    readAsLong(1000L),
    readAsDouble(1000.0),
).joinToString(", ")
