// KOTLINC_VERSION: [2.5.0,)

// LANGUAGE: +CompanionBlocks +CompanionExtensions

// FILE: Library.kt
package initialization

class Receiver
class Other

companion val Receiver.broken: String = throw IllegalStateException("an extension exception")
companion val Receiver.sibling: String = "value"
companion val Other.second: String = "other"
val ordinary: String = "ordinary"

// FILE: Main.kt
import initialization.*

private fun failureOf(read: () -> String): Throwable? {
    try {
        read()
    } catch (failure: Throwable) {
        return failure
    }
    return null
}

fun box(): String {
    val first = failureOf { Receiver.broken }
    if (first?.let { it::class.simpleName } != "ExceptionInInitializerError") return "first: $first"
    if (first?.message != null || first?.cause?.message != "an extension exception") return "cause: $first"
    for (failure in listOf(
        failureOf { Receiver.broken },
        failureOf { Receiver.sibling },
        failureOf { Other.second },
        failureOf { ordinary },
    )) {
        if (failure?.let { it::class.simpleName } != "NoClassDefFoundError") return "repeat: $failure"
        if (failure?.message?.startsWith("Could not initialize ") != true) return "repeat message: $failure"
    }
    return "OK"
}
