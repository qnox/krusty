// A function reference keeps its reflection type where a function type is only expected of it, so
// the value of an elvis or `!!` over references is cast to `KFunction`.
fun baz(i: Int) = i

fun <T> bar(x: T): T = x

fun nullableFun(): ((Int) -> Int)? = null

fun box(): String {
    val elvis: (Int) -> Int = bar(nullableFun() ?: ::baz)
    val nonNullElvis: (Int) -> Int = bar(::baz ?: ::baz)
    val asserted: (Int) -> Int = bar(::baz!!)
    return if (elvis(1) + nonNullElvis(1) + asserted(1) == 3) "OK" else "fail"
}
