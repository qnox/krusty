// A member of a type-parameter receiver is dispatched through the class declaring it. The value is
// erased to its first bound, and kotlinc casts it to that declaring class whenever the two differ,
// even when the erased bound inherits the member (`T : J` reading `I.i`).
interface X { fun foo() = "O" }
interface Z { fun bar() = "K" }
interface W : X, Z

open class P { open fun p() = "P" }
open class Q : P()

fun <T : W> viaSubinterface(t: T): String = t.foo()
fun <T> viaTwoBounds(t: T): String where T : W, T : Z = t.foo() + t.bar()
fun <T> erasureIsOwner(t: T): String where T : X, T : W = t.foo()
fun <T : Q> viaSubclass(t: T): String = t.p()

fun box(): String {
    val w = object : W {}
    if (viaSubinterface(w) != "O") return "fail: viaSubinterface"
    if (viaTwoBounds(w) != "OK") return "fail: viaTwoBounds"
    if (erasureIsOwner(w) != "O") return "fail: erasureIsOwner"
    return if (viaSubclass(Q()) == "P") "OK" else "fail: viaSubclass"
}
