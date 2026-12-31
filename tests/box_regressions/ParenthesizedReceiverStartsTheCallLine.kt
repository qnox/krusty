// WITH_STDLIB

infix fun Boolean.shouldBe(expected: Boolean) {
    check(this == expected)
}

fun Boolean.weight(): Int = if (this) 1 else 0

fun check(values: Map<String, Int>): Int {
    (
        values.containsKey("first") ||
            values.containsKey("second")
    ) shouldBe true
    val weight = (
        values.containsKey("first") ||
            values.containsKey("second")
    ).weight()
    return weight + values.size
}

fun box(): String = if (check(mapOf("first" to 1)) == 2) "OK" else "fail"
