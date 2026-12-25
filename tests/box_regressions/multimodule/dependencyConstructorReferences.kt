// WITH_STDLIB
// MODULE: library
// FILE: Library.kt
package fixture

class Holder(val value: Int)

class Pair2(val first: String, val second: Holder?)

// A library body references the constructors of its classes: each reference constructs through the
// selected constructor, a nullable parameter included.
fun holderFactory(): (Int) -> Holder = ::Holder

fun pairFactory(): (String, Holder?) -> Pair2 = ::Pair2

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val holder = holderFactory()(7)
    if (holder.value != 7) return "holder: ${holder.value}"
    val pairs = pairFactory()
    val full = pairs("a", holder)
    if (full.first != "a" || full.second !== holder) return "pair with holder"
    val empty = pairs("b", null)
    if (empty.first != "b" || empty.second != null) return "pair without holder"
    return "OK"
}
