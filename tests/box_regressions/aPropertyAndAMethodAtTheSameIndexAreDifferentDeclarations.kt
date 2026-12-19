// A member PROPERTY and a member FUNCTION at the same index in their own lists.
// 
// Both were addressed as "member N of this class", so `object D { val base = 1; fun f() = … }`
// gave `base` and `f` the same memo key: a demand for one was answered with the other's type.
// Silently, and only when the two happened to occupy the same position.

object Registry {
  val base = 100
  fun scaled(x: Int) = x * 2 + base
  fun total(a: Int, b: Int) = a + b + base
}
fun apply1(f: (Int) -> Int, v: Int) = f(v)
fun apply2(f: (Int, Int) -> Int, a: Int, b: Int) = f(a, b)
fun box(): String =
  if (apply1(Registry::scaled, 3) == 106 && apply2(Registry::total, 4, 5) == 109)
  "OK" else "FAIL"
