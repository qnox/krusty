// WITH_STDLIB

import kotlin.random.Random

fun box(): String {
    // The dependency bodies construct the exception. This source only catches it.
    val index = if (Random.Default.nextBoolean()) 1 else 2
    return try {
        emptyList<String>()[index]
        "an empty list accepted index $index"
    } catch (failure: IndexOutOfBoundsException) {
        if (failure.message.isNullOrEmpty()) "missing initializer message" else "OK"
    }
}
