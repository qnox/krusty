fun box(): String {
    val a = listOf({ y: Int -> y + 1 })
    if (a[0](1) != 2) return "FAIL a"
    return "OK"
}
