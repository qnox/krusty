// A non-null `Result` and a value class over `Any?` complete with the carrier, including through
// a fun interface. A scalar and a nullable `Result?` still cross as the box. None of these calls
// suspend, so the caller must not cast the carrier to the value class.

import kotlin.coroutines.*
OPTIONAL_JVM_INLINE_ANNOTATION value class Wrap(val v: Any?)
OPTIONAL_JVM_INLINE_ANNOTATION value class Count(val n: Int)
fun interface ResultProvider { suspend fun getResult(): Result<String> }
var out = ""
@Suppress("RESULT_CLASS_IN_RETURN_TYPE")
suspend fun make(): Result<String> = Result.success("R")
suspend fun makeWrap(): Wrap = Wrap("W")
suspend fun makeCount(): Count = Count(1)
@Suppress("RESULT_CLASS_IN_RETURN_TYPE")
suspend fun makeNullable(): Result<String>? = Result.success("N")
suspend fun handle(provider: ResultProvider) { out += provider.getResult().getOrThrow() }
suspend fun runAll() {
out += make().getOrThrow()
out += makeWrap().v as String
out += makeCount().n.toString()
out += makeNullable()!!.getOrThrow()
handle { Result.success("S") }
}
fun box(): String {
val body: suspend () -> Unit = { runAll() }
body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
return if (out == "RW1NS") "OK" else out
}
