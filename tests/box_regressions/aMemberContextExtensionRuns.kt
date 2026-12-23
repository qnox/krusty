// …and it runs: the body reads its receiver and context from the slots the signature assigns them,
// and the call site pushes them in that order.
// FILE: main.kt
// LANGUAGE: +ContextParameters
package repro
class Src(val n: Int)
class Owner {
  context(c: String) fun Src.memExt(x: Int): String = c + n + x
  fun go(): String = with("k") { Src(7).memExt(1) }
}
fun box(): String = if (Owner().go() == "k71") "OK" else "fail"
