// A function reference keeps its reflection type where a function type is only expected of it, so
// the value of an elvis or `!!` over references is cast to `KFunction`. That type stays acceptable
// where the function type is expected through a type parameter.
fun baz(i: Int) = i

fun <T> bar(x: T): T = x

fun nullableFun(): ((Int) -> Int)? = null

fun hof(f: (Int) -> Int) = f(1)

class C {
    fun m(i: Int) = i
}

fun box(): String {
    val elvis: (Int) -> Int = bar(nullableFun() ?: ::baz)
    val nonNullElvis: (Int) -> Int = bar(::baz ?: ::baz)
    val asserted: (Int) -> Int = bar(::baz!!)
    val inferred = hof(bar(::baz))
    val listed: List<(Int) -> Int> = listOf(::baz, C()::m)
    val sum = elvis(1) + nonNullElvis(1) + asserted(1) + inferred + listed[0](1) + listed[1](1)
    return if (sum == 6) "OK" else "fail"
}
