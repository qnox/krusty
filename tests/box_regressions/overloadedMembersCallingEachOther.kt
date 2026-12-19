// OVERLOADED MEMBERS with inferred returns, one calling the other.
// 
// A name alone cannot choose between overloads, so the by-spelling index drops them and both
// settled to `Unit`. The CALL can choose — it knows its argument types — and must never choose a
// candidate that is already being computed: `foo()` asking for `foo` with no arguments would pick
// itself, closing a cycle that is an artefact of the choice and declining it for good.

class Holder {
  private fun pick() = pick(1)
  private fun pick(i: Int) = "OK"
  fun read() = pick()
}
fun box(): String = Holder().read()
