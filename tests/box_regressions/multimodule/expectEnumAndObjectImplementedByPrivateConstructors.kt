// LANGUAGE: +MultiPlatformProjects
// WITH_STDLIB
// An expected enum class or object owes no constructor: the implementation's is private to it, so
// an enum may take parameters and an object may be named by an alias to a dependency's object.

// MODULE: common
// FILE: Common.kt
package p

expect enum class Order {
    BIG,
    LITTLE,
}

expect object Sets

fun commonBox(): String {
    val sets: Any = Sets
    return "${Order.BIG}${Order.LITTLE}${sets == Sets}"
}

// MODULE: platform()()(common)
// FILE: Platform.kt
package p

actual enum class Order(val size: Int) {
    BIG(1),
    LITTLE(2),
}

actual typealias Sets = kotlin.text.Charsets

fun box(): String {
    val result = commonBox() + Order.BIG.size + Order.LITTLE.size
    return if (result == "BIGLITTLEtrue12") "OK" else result
}
