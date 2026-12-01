class Scope<T> { fun send(value: T) {} }
class Flow<T>(val scope: Scope<T>)
class Bus
fun <T> Bus.subscribe(listener: Scope<T>.() -> Unit): Flow<T> {
  val scope = Scope<T>()
  scope.listener()
  return Flow(scope)
}
fun <T, R : Any> Flow<T>.mapNotNull(transform: (T) -> R?): Flow<R> = Flow(Scope())
fun length(value: String?): Int? = value?.length
fun make(bus: Bus): Flow<Int> = bus.subscribe {
  send(null)
  send("value")
}.mapNotNull { length(it) }
fun box(): String {
  make(Bus())
  return "OK"
}
