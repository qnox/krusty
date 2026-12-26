// WITH_STDLIB
// An arrow written by a function type inside braces (a cast target, a type argument) does not make
// the braces a lambda with parameters. A lambda's own parameter list, whatever types it declares,
// still does.

fun <T> supply(make: () -> T): T = make()

fun box(): String {
    val stored: Any = { "a" }
    val cast = stored.let { it as () -> String }

    val typed = supply { supply<() -> String> { { "b" } } }

    val listed = supply {
        listOf<Pair<String, () -> String>>(
            "c" to { "d" },
        )
    }

    val parameters = { first: (Int) -> String, second: Map<String, () -> Int>, (third, fourth): Pair<Int, Int> ->
        first(third + fourth) + second.getValue("k")()
    }
    val applied = parameters({ n: Int -> "e$n" }, mapOf("k" to { 7 }), 1 to 2)

    val result = cast() + typed() + listed[0].first + listed[0].second() + applied
    return if (result == "abcde37") "OK" else result
}
