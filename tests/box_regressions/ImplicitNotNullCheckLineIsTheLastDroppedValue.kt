// TARGET_BACKEND: JVM
// WITH_STDLIB

fun note(s: String) {}

fun use(s: String) {}

fun nextInt(): Int = 1

fun dropped(x: Int): String =
    when (x) {
        1 -> "a"
        else -> {
            val sb = StringBuilder()
            sb.append("p")
            sb.toString()
        }
    }

fun droppedInLoop(x: Int): String =
    when (x) {
        1 -> "a"
        else -> {
            val sb = StringBuilder()
            for (i in 0..x) {
                sb.append(i)
            }
            sb.toString()
        }
    }

fun droppedOnlyInsideAnInlinedLambda(x: Int): String =
    when (x) {
        1 -> "a"
        else -> {
            val sb = StringBuilder()
            run {
                sb.append("n")
                note("z")
            }
            sb.toString()
        }
    }

fun droppedUnitOnly(x: Int): String =
    when (x) {
        1 -> "a"
        else -> {
            val sb = StringBuilder("q")
            note("z")
            sb.toString()
        }
    }

fun readsALocalOnAnotherLine(flag: Boolean): String {
    val x = if (flag) { StringBuilder("v").append("w"); 1 } else 2
    return listOf(
        "a",
        "$x",
    ).joinToString()
}

fun n1(flag: Boolean): Int {
    val x = if (flag) { nextInt()
        java.lang.String.valueOf(1) } else "b"
    println("m")
    use(x)
    note(
        x)
    return x.length
}

fun n3(l: List<Int>): String {
    val x = run { val sb = StringBuilder()
        sb.append("a")
        java.lang.String.valueOf(sb) }
    use(x)
    return x
}

fun box(): String {
    if (readsALocalOnAnotherLine(true) != "a, 1") return "local"
    if (n1(true) != 1 || n1(false) != 1) return "n1"
    if (n3(emptyList()) != "a") return "n3"

    if (dropped(2) != "p") return "dropped"
    if (droppedInLoop(2) != "012") return "loop"
    if (droppedOnlyInsideAnInlinedLambda(2) != "n") return "lambda"
    if (droppedUnitOnly(2) != "q") return "unit"
    return "OK"
}
