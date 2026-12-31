// Kotlin promises no identity for a boxed scalar. kotlinc-native boxes a scalar again each time one
// is stored into a generic position, even when it was just read out of a box; krusty's Native
// runtime hands back the box it read.
fun sameBoxAfterRead(original: Any): String {
    val number: Int = original as Int
    val again: Any = number
    return if (again === original) "same box" else "new box"
}

// The box travels between two holders of `Any`, not through a list: a runtime list of `Int`s may keep
// the numbers (`NativeListKeepsBoxedInts`), and what is observed here is the unbox and the box.
class Holder(val value: Any)

fun sameBoxThroughHolders(): String {
    val source = Holder(1000)
    val number = source.value as Int
    val sink = Holder(number)
    return if (sink.value === source.value) "same box" else "new box"
}

fun box(): String = sameBoxAfterRead(1000) + "; " + sameBoxThroughHolders()
