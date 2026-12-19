interface Sum {
    fun f(a: Long = 1L, b: Long = 2L): Long
}
OPTIONAL_JVM_INLINE_ANNOTATION value class Base(val x: Long) : Sum {
    override fun f(a: Long, b: Long) = a + b + x
}
fun call(): Long = Base(2L).f()
fun box(): String = if (call() == 5L) "OK" else "fail"
