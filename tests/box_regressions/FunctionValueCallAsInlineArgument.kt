fun matches(g: () -> Int): Boolean {
    check(g() == 21)
    require(g() < 30)
    return g() == 21
}

fun box(): String = if (matches { 21 }) "OK" else "fail"
