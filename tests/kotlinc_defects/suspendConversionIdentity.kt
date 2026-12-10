import kotlin.coroutines.*
import kotlin.reflect.KCallable
import kotlin.reflect.KSuspendFunction0

private fun accept(f: suspend () -> String): suspend () -> String = f
private fun convert(f: () -> String): suspend () -> String = accept(f)
private val original: () -> String = { "value" }

fun box(): String {
    val a = convert(original)
    val b = convert(original)
    var result: String? = null
    a.startCoroutine(Continuation<String>(EmptyCoroutineContext) { result = it.getOrThrow() })
    val reflection: Any = a
    return "${a == b}/${(a as? KCallable<*>)?.name}/${reflection is KSuspendFunction0<*>}/$result"
}
