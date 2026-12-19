// JVM_PLATFORM_BEHAVIOR: GenericNumberAssertionChecksExactWrapper
@Suppress("UNCHECKED_CAST")
fun <T> f() = 1L as T
fun box(): String {
    val x: Int = f()!!
    return if (x == 1) "OK" else "fail: $x"
}
