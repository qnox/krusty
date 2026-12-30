// A branch behind a `false` condition, or after a `true` one, is never written, and neither is a
// class declared only there. Names still count the declarations that are not written.

package dead

fun a(s: String) = 1
fun b(s: String) = 2
const val NO = false

fun first(): (String) -> Int = if (true) ::a else ::b
fun second(): (String) -> Int = if (false) ::a else ::b
fun constant(): (String) -> Int = if (NO) ::a else ::b
fun negated(): (String) -> Int = if (!true) ::a else ::b
fun arms(x: Int): (String) -> Int = when { x > 0 -> ::a; true -> ::b; else -> ::a }
fun objects(x: Int): Any {
    val v = when { x > 0 -> object {}; false -> object {}; true -> object {}; else -> object {} }
    return v
}
fun named() { if (false) { class L { fun f() = object {} }; println(L()) } }
fun nested() { if (false) println(object { fun f() = object {} }) }
fun inlined() { if (false) run { println(object {}) } }
fun suspending() { if (false) { val s: suspend () -> Unit = {}; println(s) } }
fun lifted() { if (false) { val f = { println(object {}) }; f() } }
inline fun failing() { check(false) }
fun dropped() { if (false) failing() }

fun box(): String {
    named()
    nested()
    inlined()
    suspending()
    lifted()
    dropped()
    objects(0)
    val got = listOf(first(), second(), constant(), negated(), arms(1), arms(0))
    val result = got.map { it("") }.joinToString("")
    return if (result == "122212") "OK" else result
}
