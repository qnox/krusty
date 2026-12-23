fun k(s: String) = s

fun f(
    b: String =
        k(
            "q"
        ),
): String = b

class C {
    fun g(
        b: String =
            k(
                "q"
            ),
    ): String = b
}

fun box(): String = if (f() == "q" && C().g() == "q") "OK" else "fail"
