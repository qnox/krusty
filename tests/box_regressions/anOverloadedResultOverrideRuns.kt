interface Sink<T> {
    fun take(x: T): Any?
}
fun reboxed(r: Result<Any?>): Any? = r
class Keep : Sink<Result<Any?>> {
    fun take(x: Int): Any? = x
    override fun take(x: Result<Any?>): Any? = reboxed(x)
}
fun pass(): Any? = Keep().take(Result.success("OK"))
fun count(): Any? = Keep().take(7)
fun box(): String = if (pass() is Result<*> && count() == 7) "OK" else "fail"
