fun interface Mapper<T> {
    fun map(value: T): T
}

fun interface Combine<A, B> {
    fun combine(a: A, b: B): A
}

val increment = Mapper<Int> { it + 1 }

fun doubled() = Mapper<Int> { v -> v + v }

fun shout() = Mapper<String> { v -> v + v.uppercase() }

fun joined() = Combine<String, Int> { a, b -> a + (b * 2) }

fun box(): String {
    if (increment.map(1) != 2) return "fail increment"
    if (doubled().map(21) != 42) return "fail doubled"
    if (shout().map("a") != "aA") return "fail shout"
    if (joined().combine("x", 2) != "x4") return "fail joined"
    return "OK"
}
