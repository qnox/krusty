
interface Sink<in T>
object Anything : Sink<Collection<Any>>
fun <T> Sink<T>.take(value: T): T = value
fun <E> producer(): List<E> = emptyList()

fun box(): String {
    val taken: List<Any> = Anything.take(producer())
    return if (taken.isEmpty()) "OK" else "taken $taken"
}
