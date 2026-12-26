fun explicit(empty: Boolean): List<Long> =
    run { if (empty) return@run emptyList<Long>(); listOf(1L) }

fun tail(empty: Boolean): List<Long> =
    run { if (empty) emptyList() else listOf(1L) }

fun swapped(empty: Boolean): List<Long> =
    run { if (!empty) return@run listOf(1L); emptyList() }

fun box(): String {
    if (explicit(true) != emptyList<Long>()) return "FAIL: explicit"
    if (tail(false) != listOf(1L)) return "FAIL: tail"
    if (swapped(true) != emptyList<Long>()) return "FAIL: swapped"
    return "OK"
}
