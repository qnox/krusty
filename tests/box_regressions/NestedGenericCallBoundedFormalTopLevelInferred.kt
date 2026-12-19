fun <C : MutableCollection<in String>> fill(c: C): C {
    c.add("x")
    return c
}

fun inferred() = fill(mutableSetOf())

fun box(): String {
    val s = inferred()
    return if (s.size == 1 && s.contains("x")) "OK" else "fail"
}
