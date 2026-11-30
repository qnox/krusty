import kotlin.coroutines.*

// Until 2.5 kotlinc suspend-converts a `null` held by a type parameter with a nullable function bound
// to an adapter that invokes it without a null check (`NullTypeParameterFunctionValueIsDereferenced`),
// so the call below reaches a `null` receiver: on 2.4 Kotlin/Wasm it is reached through kotlinc's own
// code alone, since every cast in a source program rejects the `null` first.
suspend fun call(f: (suspend () -> String?)?): String = if (f == null) "null" else "adapter:" + f()

suspend fun <F : (() -> String?)?> typeParameter(f: F) = call(f)

fun box(): String {
    var result: Result<String>? = null
    suspend { typeParameter(null) }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.fold({ it }, { if (it is NullPointerException) "NullPointerException" else "other" })
}
