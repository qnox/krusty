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
fun box(): String = if (b() == 6 && c() == 6) "OK" else "fail"
