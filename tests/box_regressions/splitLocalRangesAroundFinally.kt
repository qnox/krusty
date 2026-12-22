fun log(sb: StringBuilder, msg: String): StringBuilder = sb.append(msg)

fun failRuntime(): Nothing = throw RuntimeException("boom")

fun catchParamSplit(outer: StringBuilder, flag: Boolean): String {
    try {
        try {
            log(outer, "T")
            if (flag) failRuntime()
        } catch (e: RuntimeException) {
            log(outer, "C")
            return outer.toString()
        } finally {
            log(outer, "F")
        }
    } catch (e: RuntimeException) {
        return outer.append("X").toString()
    }
    return outer.toString()
}

fun tryLocalAndNestedFinally(outer: StringBuilder, flag: Boolean): String {
    try {
        log(outer, "T1")
        val inner = 1
        try {
            log(outer, "T2:$inner")
            if (flag) return outer.toString()
        } finally {
            log(outer, "F2")
        }
    } finally {
        log(outer, "F1")
    }
    return outer.toString()
}

fun loopLocalInsideTry(outer: StringBuilder, flag: Boolean): String {
    try {
        log(outer, "T")
        for (i in 1..2) {
            log(outer, "L:$i")
            if (flag) return outer.toString()
        }
    } finally {
        log(outer, "F")
    }
    return outer.toString()
}

inline fun <T> inlineWithCatchFinally(sb: StringBuilder, block: () -> T): T? {
    try {
        return block()
    } catch (e: IllegalStateException) {
        sb.append("IC")
        return null
    } finally {
        sb.append("IF")
    }
}

fun testInline(): String {
    val sb = StringBuilder()
    val res = inlineWithCatchFinally(sb) {
        sb.append("B")
        throw IllegalStateException("x")
    }
    return "${sb}:$res"
}

fun box(): String {
    val sb1 = StringBuilder()
    val r1 = catchParamSplit(sb1, true)
    if (r1 != "TC" || sb1.toString() != "TCF") return "fail1: $r1 / $sb1"

    val sb2 = StringBuilder()
    val r2 = tryLocalAndNestedFinally(sb2, true)
    if (r2 != "T1T2:1" || sb2.toString() != "T1T2:1F2F1") return "fail2: $r2 / $sb2"

    val sb3 = StringBuilder()
    val r3 = loopLocalInsideTry(sb3, true)
    if (r3 != "TL:1" || sb3.toString() != "TL:1F") return "fail3: $r3 / $sb3"

    val r4 = testInline()
    if (r4 != "BICIF:null") return "fail4: $r4"

    return "OK"
}
