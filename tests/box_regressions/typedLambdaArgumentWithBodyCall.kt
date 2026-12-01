fun box(): String {
    val a = listOf({ y: Int -> y + 1 })
    if (a[0](1) != 2) return "FAIL listOf"
    val b = setOf({ y: Int -> y + 2 })
    if (b.first()(1) != 3) return "FAIL setOf"
    val c = arrayOf({ y: Int -> y * 3 })
    if (c[0](2) != 6) return "FAIL arrayOf"
    return "OK"
}
