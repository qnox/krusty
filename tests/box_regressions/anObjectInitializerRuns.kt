fun make(): String = "x"

object Settings {
    val a: String =
        make()

    val b = make()
}

object Tags {
    val d: Any = listOf(
        "q",
    )
}

fun box(): String =
    if (Settings.a == "x" && Settings.b == "x" && (Tags.d as List<*>).single() == "q") "OK" else "fail"
