// The cast of an inlined call's result to a nullable declared type is marked on the call's line again,
// because kotlinc forgets its last line after an inlined body.
fun a(x: String): CharSequence? = run { x }

fun b(x: String?): CharSequence? = run { x }

fun box(): String = if (a("O").toString() + b("K").toString() == "OK") "OK" else "FAIL"
