// A call through the `invoke` CONVENTION, in both spellings.
// 
// `method(i)` and `method.invoke(i)` reach the same declaration, and neither spells `invoke` where
// a bare-name or a qualified demand looks: the first names a value, the second a member of a class
// that has no member of that name written at the call. Both ask for `invoke` on the callee's type.

class Doubler { operator fun invoke(n: Int) = n * 2 }
fun direct(d: Doubler, n: Int) = d(n)
fun spelled(d: Doubler, n: Int) = d.invoke(n)
fun box(): String =
  if (direct(Doubler(), 3) == 6 && spelled(Doubler(), 4) == 8) "OK" else "FAIL"
