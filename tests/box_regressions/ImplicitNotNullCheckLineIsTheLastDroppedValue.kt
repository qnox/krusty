// WITH_STDLIB

fun note(s: String) {}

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

fun box(): String {
    if (readsALocalOnAnotherLine(true) != "a, 1") return "local"

    if (dropped(2) != "p") return "dropped"
    if (droppedInLoop(2) != "012") return "loop"
    if (droppedOnlyInsideAnInlinedLambda(2) != "n") return "lambda"
    if (droppedUnitOnly(2) != "q") return "unit"
    return "OK"
}
