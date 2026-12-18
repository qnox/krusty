fun make(): String = "x"

val a: String =
    make()

val b = make()

val d = listOf(
    "q",
)

fun box(): String = if (a == "x" && b == "x" && d.single() == "q") "OK" else "fail"
