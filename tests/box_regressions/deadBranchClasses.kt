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
val topProp = 1
fun unboundProperty(): Any? = if (false) String::length else null
fun boundProperty(): Any? = if (false) "a"::length else null
fun topProperty(): Any? = if (false) ::topProp else null

fun box(): String {
    named()
    nested()
    inlined()
    suspending()
    lifted()
    dropped()
    objects(0)
    if (unboundProperty() != null || boundProperty() != null || topProperty() != null) {
        return "FAIL"
    }
    val got = listOf(first(), second(), constant(), negated(), arms(1), arms(0))
    val result = got.map { it("") }.joinToString("")
    return if (result == "122212") "OK" else result
}

// Classes kotlinc still writes: it moves those declared in an instance initializer into the class,
// and it does not see a `&&`, `||` or conditional condition as constant.
enum class Entry { P, Q }
open class Base(val value: Any)
class Initialized { val value: Any = if (false) object {} else 1 }
class Declaring { init { if (false) { class Local; println(Local()) } } }
class Referring { val value: Any = if (false) ::a else 1 }
class Suspending { init { if (false) { val s: suspend () -> Unit = {}; println(s) } } }
class Running { init { run { if (false) println(object {}) } } }
class Secondary { constructor() { if (false) println(object {}) } }
class Passing : Base(if (false) object {} else 1)
object Single { val value: Any = if (false) object {} else 1 }
fun anonymous() = object { init { if (false) println(object {}) } }
fun both(): Any = if (NO && true) object {} else 1
fun either(): Any = if (false || true) 1 else object {}
fun negatedBoth(): Any = if (!(NO && true)) 1 else object {}
fun compoundBoth(): Any = if ((NO && true) == false) 1 else object {}
fun doubleBoth(): Any = if (!!(NO && true)) object {} else 1
fun conditional(): Any = if (if (true) false else true) object {} else 1
fun compared(): Any = if (1 > 2) object {} else 1
fun switched(e: Entry) { if (false) { when (e) { Entry.P -> println(1); Entry.Q -> println(2) } } }
fun owned() { if (false) { class Outer { constructor() { println(object {}) } }; println(Outer()) } }
fun held() { if (false) { class Holder { val make = { object {} } }; println(Holder().make()) } }
