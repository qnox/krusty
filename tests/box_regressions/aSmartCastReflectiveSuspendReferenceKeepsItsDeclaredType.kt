// A reflective suspend reference smart cast to its `KFunction2` view keeps its declared
// `KSuspendFunction1` type, so testing that type with a covariantly wider result is an upcast.
import kotlin.coroutines.Continuation
import kotlin.coroutines.SuspendFunction1
import kotlin.reflect.KFunction2
import kotlin.reflect.KSuspendFunction1

class Counter(val base: Int) {
suspend fun add(x: Int) = base + x
}

fun reflective(ref: KSuspendFunction1<Int, Int>): Boolean {
@Suppress("UNCHECKED_CAST")
ref as KFunction2<Int, Continuation<Int>, Any?>
return ref is KSuspendFunction1<Int, Any?> && ref is SuspendFunction1<Int, Any?>
}

fun box(): String = if (reflective(Counter(1)::add)) "OK" else "FAIL"
