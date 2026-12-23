interface Sink<T> {
    fun take(x: T): Any?
}
fun reboxed(r: Result<Any?>): Any? = r
class Keep : Sink<Result<Any?>> {
    override fun take(x: Result<Any?>): Any? = reboxed(x)
}
fun pass(): Any? = Keep().take(Result.success("OK"))
fun box(): String = if (pass() is Result<*>) "OK" else "fail"
