// KOTLINC_VERSION: [2.5.0,)
// Before 2.5, kotlinc takes this input as one element of the array (KT-90169), which
// varargReferenceTypeVariableInput.kt pins.
fun <T> applied(value: T, f: (T) -> Int): Int = f(value)

fun box(): String {
    fun <E> count(vararg xs: E): Int = xs.size
    val inferred = applied(arrayOf("a", "b"), ::count)
    return if (inferred == 2) "OK" else "inferred $inferred"
}
