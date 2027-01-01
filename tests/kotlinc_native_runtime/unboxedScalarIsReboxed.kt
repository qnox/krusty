// Kotlin promises no identity for a boxed scalar. kotlinc-native boxes a scalar again each time one
// is stored into a generic position, even when it was just read out of a box; krusty's Native
// runtime hands back the box it read. Only a scalar a primitive-typed declaration held is boxed
// again: a generic result handed straight to a generic position keeps its box on both.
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

// A generic result handed straight to a generic position: no declaration of a primitive type held the
// number in between, so its box travels on.
class Held<T>(val value: T)

fun same(a: Any?, b: Any?): String = if (a === b) "same box" else "new box"

fun straightFromAProperty(): String {
    val held = Held(1000L)
    return same(held.value, held.value)
}

fun straightFromALibraryCall(): String {
    val from: Set<Double> = linkedSetOf(1.5, 2.5)
    return same(from.first(), from.first())
}

fun throughAnAssignment(): String {
    val from: Set<Double> = linkedSetOf(1.5, 2.5)
    var number = 0.0
    number = from.first()
    return same(from.first(), number)
}

fun box(): String =
    listOf(
        sameBoxAfterRead(1000),
        sameBoxThroughHolders(),
        straightFromAProperty(),
        straightFromALibraryCall(),
        throughAnAssignment(),
    ).joinToString("; ")
