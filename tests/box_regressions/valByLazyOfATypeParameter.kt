// A delegate typed by an enclosing declaration's type parameter keeps that parameter: `Lazy<T>.
// getValue` applies to the delegate's `Lazy<T>` as the call binds it. Reading the extension's
// classpath receiver at its bound instead (`Lazy<Any>`) retried the delegate as `Lazy<Any>`, whose
// `Any` result the declared `T` refined back to `Lazy<T>`, and the checker never finished.
private class Holder<T>(value: T) {
  val held: T by lazy { value }
}
class Bounded<T : CharSequence>(value: T) {
  val held: T by lazy { value }
}
fun <T> local(value: T): T {
  val held: T by lazy { value }
  return held
}
fun box(): String = Holder("O").held + Bounded("K").held + local("")
