// A CALLABLE REFERENCE whose target's return is not determined yet.
// 
// The reference's type is built from the target's, so the marker travels into everything built on
// it. The reference spells its own target, so the same demands a call uses answer it — and a
// function reference types as the function type once the return is in hand, which is the shape a
// determined target produces and what every consumer of a function-valued declaration reads.

class Owner {
  fun first() = 111
  fun second(n: Int) = n
}
fun plain(o: Int, k: Int) = o + k
fun Owner.combine() = (Owner::first).let { it(this) } + (Owner::second).let { it(this, 222) }
fun useModule() = (::plain).let { it(111, 222) }
fun box(): String =
  if (Owner().combine() == 333 && useModule() == 333) "OK" else "FAIL"
