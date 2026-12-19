// The same through a SAFE call, which is that read guarded rather than a different one.

fun String.head2() = if (length >= 2) subSequence(0, 2) else null
fun matches(s: String?) = 2 == s?.head2()?.length
fun box(): String = if (matches("123") && !matches(null)) "OK" else "FAIL"
