// An INTERSECTION bound that names the parameter it bounds.
// 
// A member not found on the erasure is retried against the remaining bounds, and `T : Comparable<T>`
// hands that retry its own receiver back. Unguarded it recursed until the stack was gone.

fun <T> width(value: T): Int where T : CharSequence, T : Comparable<T> = value.length
fun box(): String = if (width("OK") == 2) "OK" else "FAIL"
