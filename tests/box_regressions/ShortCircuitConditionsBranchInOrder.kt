// WITH_STDLIB
// `&&` and `||` that decide an `if`, a `when` arm or a loop evaluate their operands left to right
// and stop at the first that settles them, also when an operand leaves instead of answering:
// a `return`, a `throw`, a `break` or a `continue` in its place.
val log = StringBuilder()

fun say(name: String, answer: Boolean): Boolean {
    log.append(name)
    return answer
}

fun taken(build: () -> Boolean): String {
    log.setLength(0)
    val answer = build()
    return "$log:$answer"
}

fun both(a: Boolean, b: Boolean): Boolean = if (say("a", a) && say("b", b)) true else false

fun either(a: Boolean, b: Boolean): Boolean = if (say("a", a) || say("b", b)) true else false

fun mixed(a: Boolean, b: Boolean, c: Boolean, d: Boolean): Boolean {
    if (say("a", a) && (say("b", b) || say("c", c)) || !say("d", d) && say("e", true)) return true
    return false
}

fun leaves(a: Boolean, b: Boolean?): String {
    if (say("a", a) && (b ?: return "returned")) return "taken"
    if (say("c", a) || (b ?: throw IllegalStateException("thrown"))) return "second"
    return "neither"
}

fun arms(value: Int): String =
    when {
        value > 0 && value % 2 == 0 -> "positive even"
        value > 0 || value == -1 -> "positive odd or minus one"
        value < -10 && value > -20 || value == -100 -> "far"
        else -> "other"
    }

fun loops(values: IntArray): String {
    val out = StringBuilder()
    var index = 0
    while (index < values.size && values[index] != 0) {
        out.append(values[index])
        index++
    }
    out.append('|')
    do {
        index--
    } while (index >= 0 && (values[index] > 1 || values[index] < -1))
    out.append(index).append('|')
    for (value in values) {
        if (value < 0 && (if (value == -3) break else true)) continue
        if (value == 0 || (if (value == 2) continue else false)) out.append('z')
        out.append(value)
    }
    return out.toString()
}

fun box(): String {
    val anded = listOf(true, false).flatMap { a -> listOf(true, false).map { b -> taken { both(a, b) } } }
    if (anded != listOf("ab:true", "ab:false", "a:false", "a:false")) return "and: $anded"
    val ored = listOf(true, false).flatMap { a -> listOf(true, false).map { b -> taken { either(a, b) } } }
    if (ored != listOf("a:true", "a:true", "ab:true", "ab:false")) return "or: $ored"

    val cases = listOf(
        taken { mixed(true, true, false, true) } to "ab:true",
        taken { mixed(true, false, true, true) } to "abc:true",
        taken { mixed(true, false, false, true) } to "abcd:false",
        taken { mixed(true, false, false, false) } to "abcde:true",
        taken { mixed(false, true, true, false) } to "ade:true",
        taken { mixed(false, true, true, true) } to "ad:false",
    )
    for ((actual, expected) in cases) if (actual != expected) return "mixed: $actual, not $expected"

    if (leaves(true, true) != "taken") return "leaves taken"
    if (leaves(true, null) != "returned") return "leaves returned"
    if (leaves(false, true) != "second") return "leaves second"
    if (leaves(false, false) != "neither") return "leaves neither"
    val thrown = try {
        leaves(false, null)
    } catch (e: IllegalStateException) {
        e.message
    }
    if (thrown != "thrown") return "leaves thrown: $thrown"

    val answers = listOf(4, 3, -1, -15, -100, -5).map(::arms)
    val expected = listOf("positive even", "positive odd or minus one", "positive odd or minus one", "far", "far", "other")
    if (answers != expected) return "arms: $answers"

    val looped = loops(intArrayOf(5, 1, 2, -2, 0, 7, -3, 9))
    if (looped != "512-2|1|51z07") return "loops: $looped"
    return "OK"
}
