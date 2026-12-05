class Scope<T> { fun send(value: T) {} }
class Flow<T>(val scope: Scope<T>)
interface Listener { fun changed(event: String) }
class Bus { fun <L : Any, T> subscribe(listener: Scope<T>.() -> L): Flow<T> {
  val scope = Scope<T>()
  scope.listener()
  return Flow(scope)
} }
fun <T, R : Any> Flow<T>.mapNotNull(transform: (T) -> R?): Flow<R> = Flow(Scope())
fun length(value: String?): Int? = value?.length
fun make(bus: Bus): Flow<Int> = bus.subscribe {
  send(null)
  object : Listener {
    override fun changed(event: String) {
      send(event)
    }
  }
}.mapNotNull { length(it) }
fun box(): String {
  make(Bus())
  return "OK"
}
