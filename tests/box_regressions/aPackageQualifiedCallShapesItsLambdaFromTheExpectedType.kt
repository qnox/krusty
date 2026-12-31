package p

fun <T> mine(block: () -> T): T = block()

fun box(): String {
    val numbers: List<Long> = kotlin.run { listOf(1) }
    val own: List<Long> = p.mine { listOf(2) }
    val length: (String) -> Int = p.mine { if (numbers.isNotEmpty()) { { it.length } } else { { 0 } } }
    if (numbers[0] != 1L || own[0] != 2L) return "Fail: $numbers $own"
    if (length("ab") != 2) return "Fail: ${length("ab")}"
    return "OK"
}
