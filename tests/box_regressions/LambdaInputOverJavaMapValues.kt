fun box(): String {
    val running = hashMapOf("a" to 1, "b" to 2, "c" to 3, "d" to 4)
    running.values.removeAll { it % 2 == 0 }
    if (running.size != 2 || running["a"] != 1 || running["c"] != 3) return "fail: removeAll ${running.size}"

    val typed: MutableMap<String, Int> = hashMapOf("a" to 1, "b" to 2)
    typed.values.removeAll { it > 1 }
    if (typed.size != 1) return "fail: typed ${typed.size}"

    val scores = linkedMapOf("x" to 5, "y" to 6)
    scores.values.retainAll { it > 5 }
    if (scores.keys.toList() != listOf("y")) return "fail: retainAll ${scores.keys}"
    return "OK"
}
