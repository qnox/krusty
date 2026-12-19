@file:Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
@kotlin.internal.LowPriorityInOverloadResolution
fun choose(a: Int = 0, value: String): Int = 7
fun choose(b: Boolean = false, c: Long = 0, value: Any): String = "normal"
fun inferred() = choose(value = "x")
fun declared(): String = choose(value = "x")
fun box(): String = if (inferred() == "normal" && declared() == "normal") "OK" else "fail"
