fun sum(): Int = run {
    val first = arrayOf(1)
    val second = arrayOf(2)
    first[0] + second[0]
}

fun box(): String = if (sum() == 3) "OK" else "FAIL"
