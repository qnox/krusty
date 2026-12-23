// The failing shape: an early labelled return whose value needs the expectation to infer.
// FILE: Main.kt
fun pick(empty: Boolean): List<Long> =
    run {
        if (empty) return@run emptyList()
        listOf(1L)
    }
fun box(): String {
    if (pick(true) != emptyList<Long>()) return "FAIL: empty"
    if (pick(false) != listOf(1L)) return "FAIL: present"
    return "OK"
}
