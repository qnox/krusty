// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the arms call a generic JDK method, whose platform result is stored, null-checked and cast.

import java.util.Objects

fun inBody(fail: Boolean): String {
    val s: String =
        try {
            Objects.requireNonNull(if (fail) throw IllegalStateException("x") else "body")
        } catch (e: Throwable) {
            Objects.requireNonNull("arm ${e.message}")
        }
    return s
}

fun inCatchOnly(fail: Boolean): String =
    try {
        if (fail) throw IllegalStateException("y")
        "plain"
    } catch (e: Throwable) {
        Objects.requireNonNull("arm ${e.message}")
    }

fun statement(): Int {
    var n = 0
    try {
        n += 1
    } catch (e: Throwable) {
        Objects.requireNonNull<Unit>(Unit)
    }
    return n
}

fun box(): String {
    if (inBody(false) != "body") return "inBody"
    if (inBody(true) != "arm x") return "inBody catch"
    if (inCatchOnly(false) != "plain") return "inCatchOnly"
    if (inCatchOnly(true) != "arm y") return "inCatchOnly catch"
    if (statement() != 1) return "statement"
    return "OK"
}
