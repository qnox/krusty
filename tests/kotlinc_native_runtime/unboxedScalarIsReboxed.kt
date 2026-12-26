// Kotlin promises no identity for a boxed scalar. kotlinc-native boxes a scalar again each time one
// is stored into a generic position, even when it was just read out of a box; krusty's Native
// runtime hands back the box it read.
fun sameBoxAfterRead(original: Any): String {
    val number: Int = original as Int
    val again: Any = number
    return if (again === original) "same box" else "new box"
}

fun sameBoxThroughList(): String {
    val source = ArrayList<Any>()
    source.add(1000)
    val sink = ArrayList<Any>()
    for (element in source) {
        val number = element as Int
        sink.add(number)
    }
    return if (sink[0] === source[0]) "same box" else "new box"
}

fun box(): String = sameBoxAfterRead(1000) + "; " + sameBoxThroughList()
