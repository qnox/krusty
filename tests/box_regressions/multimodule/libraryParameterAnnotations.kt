// A library whose function parameters carry annotations, read by a program linked against its KLIB.
// MODULE: lib
// FILE: Tags.kt
package fixture

@Target(AnnotationTarget.VALUE_PARAMETER)
@Retention(AnnotationRetention.RUNTIME)
annotation class Tag(val name: String)

fun tagged(@Tag("first") x: Int, y: Int, @Tag("third") @Suppress("UNUSED_PARAMETER") z: String): String = "$x$y$z"

fun String.extended(@Tag("count") count: Int): String = this + count

inline fun inlined(@Tag("block") block: () -> String): String = block()

class Holder(@Tag("primary") val size: Int, @Tag("plain") plain: Int) {
    constructor(@Tag("secondary") only: String) : this(only.length, 0)

    fun member(@Tag("member") q: Int): Int = q + 1
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (tagged(1, 2, "3") != "123") return "tagged"
    if ("a".extended(4) != "a4") return "extended"
    if (inlined { "b" } != "b") return "inlined"
    if (Holder(1, 2).member(5) != 6) return "member"
    if (Holder("abc").size != 3) return "secondary"
    return "OK"
}
