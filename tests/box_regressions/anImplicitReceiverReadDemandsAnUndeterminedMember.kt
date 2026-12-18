// A member read through the IMPLICIT receiver, where the member selection beats the scope binding.
// 
// Walking the receiver tower is correct — a nearer receiver's same-named property must win — but
// the selection reads the symbol table, which still holds the marker while that member is being
// determined. Undetermined is not a type to win with.

class Counter {
  val step = 2
  fun advance(n: Int) = n * step
}
fun box(): String = if (Counter().advance(3) == 6) "OK" else "FAIL"
