// A MEMBER EXTENSION called on a receiver that is not the class declaring it.
// 
// `fun Outer.tag()` declared inside `Inner` is reached as `Outer(…).tag()`, so the call's receiver
// names `Outer` — which declares nothing of that name. The declaring class is on the `this` tower,
// so a qualified call falls back to it rather than giving up.

class Outer(val value: String) {
  inner class Inner {
    fun Outer.tag() = value
  }
}
fun Outer.Inner.read() = Outer("OK").tag()
fun box(): String = Outer("FAIL").Inner().read()
