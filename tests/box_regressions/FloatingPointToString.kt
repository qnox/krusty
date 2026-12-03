fun box(): String {
    val doubles = doubleArrayOf(0.1, 1.0 / 3.0, 1.5, 123.456, 2.0 / 3.0)
    val expected = listOf("0.1", "0.3333333333333333", "1.5", "123.456", "0.6666666666666666")
    for (i in doubles.indices) {
        val text = doubles[i].toString()
        if (text != expected[i]) return "Fail: ${expected[i]} != $text"
    }
    if (0.1f.toString() != "0.1") return "Fail float"
    if ((1.0f / 3.0f).toString() != "0.33333334") return "Fail float third"
    return "OK"
}
