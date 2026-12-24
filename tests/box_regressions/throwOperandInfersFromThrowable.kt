fun <T> make(): T = RuntimeException("ok") as T

fun fails(): Nothing = throw make()

val unit: Unit = try {
    throw make()
} catch (e: RuntimeException) {
    Unit
}

fun box(): String {
    try {
        fails()
    } catch (e: RuntimeException) {
        return e.message!!
    }
    return "fail"
}
