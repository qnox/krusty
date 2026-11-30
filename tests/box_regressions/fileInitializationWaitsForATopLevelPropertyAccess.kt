// KOTLINC_VERSION: [2.5.0,)
// ^kotlinc-wasm before 2.5 initializes a file on the first use of any declaration of it (KT-91167), so
// its answer differs here; the JVM and kotlinc-native already initialize on first top-level access.
// FILE: log.kt
var l = ""

fun log(a: String) {
    l += a + ";"
}

// FILE: lib.kt
private val hidden = run {
    log("hidden")
    "H"
}

val visible = run {
    log("visible")
    "V"
}

class Holder {
    init {
        log("Holder")
    }
    val reference: () -> Unit = ::note
    val lambda: () -> Unit = { log("lambda") }
    fun readHidden() = hidden
}

fun note() {
    log("note")
}

object Singleton {
    init {
        log("Singleton")
    }
    val lambda: () -> Unit = { log("singleton lambda") }
}

class WithCompanion {
    companion object {
        init {
            log("Companion")
        }
        val lambda: () -> Unit = { log("companion lambda") }
    }
}

// FILE: main.kt
fun box(): String {
    log("S")
    val holder = Holder()
    Singleton.lambda()
    WithCompanion.lambda()
    holder.lambda()
    log("M")
    val untouched = "S;Holder;Singleton;singleton lambda;Companion;companion lambda;lambda;M;"
    if (l != untouched) return "touched early: $l"

    if (holder.readHidden() != "H") return "hidden: ${holder.readHidden()}"
    if (l != untouched + "hidden;visible;") return "first read: $l"

    if (visible != "V") return "visible: $visible"
    holder.readHidden()
    if (l != untouched + "hidden;visible;") return "second read: $l"
    return "OK"
}
