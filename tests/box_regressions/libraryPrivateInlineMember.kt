// A library class whose public members call one of its private inline members, the shape of
// kotlinx serialization's `StreamingJsonEncoder.composerAs`. A library's private member has no
// provider declaration; the library's own bodies call it and emit it with the class. Kotlin
// 2.2's compiler serializes such a member under a public identity, which is what the Native
// fixture KLIB `tests/fixtures/klib_private_member/holder.klib` holds.
// MODULE: lib
package fixture

class Holder(private val base: Int) {
    private inline fun <reified T : Any> make(build: (Int) -> T): T = build(base)

    fun text(): String = make { "v=$it" }

    fun next(): Int = make { it + 1 }
}

// MODULE: main(lib)
package fixture

fun box(): String {
    val holder = Holder(2)
    if (holder.text() != "v=2") return "text"
    if (holder.next() != 3) return "next"
    return "OK"
}
