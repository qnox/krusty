// FIX_KOTLINC_DEFECTS: GenericNumberAssertionChecksExactWrapper
var order = ""

fun mark(name: String): Int {
    order += name
    return 0
}

@Suppress("UNCHECKED_CAST")
fun <T> f(a: Int, b: Int) = 1L as T

fun box(): String {
    val i: Int = f(b = mark("b"), a = mark("a"))!!
    return if (i == 1 && order == "ba") "OK" else "fail: $i $order"
}
