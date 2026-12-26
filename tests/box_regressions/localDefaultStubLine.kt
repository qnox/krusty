fun top(
    a: String,
    f: (String) -> String = { it }
): String = f(a)

fun box(): String {
    fun run(
        a: String,
        f: (String) -> String = { it }
    ): String = f(a)

    return if (top("O") + run("K") == "OK") "OK" else "fail"
}
