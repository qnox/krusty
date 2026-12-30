fun id(x: Int) = x + 1
fun <T, R> ap(x: T, f: (T) -> R) = f(x)
fun b(): Int {
    fun id() = 4
    return ap(1, ::id) + id()
}
fun c(): Int {
    fun id() = 4
    val f: (Int) -> Int = ::id
    return f(1) + id()
}
fun d(): Int {
    fun id(x: Int) = 20
    fun inner(): Int {
        fun id() = 3
        val f: (Int) -> Int = ::id
        return f(1)
    }
    return inner()
}

fun box(): String = if (d() != 20) "enclosing local" else if (b() == 6 && c() == 6) "OK" else "fail"
