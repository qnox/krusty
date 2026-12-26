// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Loose(val value: Any?)

fun <R> produce(block: () -> R): R = block()

fun loose(value: String): Loose = Loose(value)

fun chosen(first: Boolean): Loose = produce { if (first) loose("a") else loose("b") }

fun orElse(given: Loose?): Loose = produce { given ?: loose("c") }

fun matched(n: Int): Result<String> = produce {
    when (n) {
        0 -> Result.success("d")
        1 -> Result.success("e")
        else -> Result.failure(IllegalStateException("f"))
    }
}

fun resultOrElse(given: Result<String>?): Result<String> = produce { given ?: Result.success("g") }

fun box(): String {
    val got = listOf(
        chosen(true).value,
        chosen(false).value,
        orElse(null).value,
        orElse(Loose("h")).value,
        matched(0).getOrNull(),
        matched(2).exceptionOrNull()?.message,
        resultOrElse(null).getOrNull(),
        resultOrElse(Result.success("i")).getOrNull(),
    ).joinToString()
    return if (got == "a, b, c, h, d, f, g, i") "OK" else got
}
