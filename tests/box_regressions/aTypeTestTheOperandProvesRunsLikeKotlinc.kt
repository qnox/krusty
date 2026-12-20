import kotlin.coroutines.Continuation
import kotlin.coroutines.SuspendFunction1
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

interface Base<out T> { val value: T }
class Impl<T>(override val value: T) : Base<T>
class Pair2<A, B>(val first: A, val second: B)

fun narrowed(b: Base<String>) = b is Impl<String>
fun starred(x: Any) = x is Impl<*>
fun readable(x: Any) = x is Base<Any?>
fun nullable(b: Base<String>?) = b is Impl<String>?
fun afterCast(x: Any): Boolean {
x as Base<String>
return x is Impl<String>
}
fun <T : Any> notNull(x: T?) = x is T
inline fun <reified T> reified(x: Any?) = x is T
fun partial(x: Pair2<String, *>) = x is Pair2<String, *>

fun suspendAfterCast(f: suspend (Int) -> Int): Boolean {
@Suppress("UNCHECKED_CAST")
f as Function2<Int, Continuation<Int>, Any?>
return f is SuspendFunction1<Int, Any?> && f is Function2<Int, Continuation<Int>, Any?>
}

fun box(): String {
var result = 0
val f: suspend (Int) -> Int = { it + 1 }
suspend { f(41) }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
val checks = listOf(
narrowed(Impl("a")), starred(Impl(1)), readable(Impl(2)), nullable(null),
afterCast(Impl("b")), notNull<String>("c"), reified<String>("d"),
partial(Pair2("e", 1)), suspendAfterCast(f), result == 42,
)
return if (checks.all { it }) "OK" else checks.toString()
}
