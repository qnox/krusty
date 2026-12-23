// FILE: Library.kt

var log: String = ""

inline fun <T> runLogged(entry: String, action: () -> T): T {
    log += entry
    return action()
}

inline operator fun String.provideDelegate(host: Any?, property: Any): String =
    runLogged("tdf($this);") { this }
// FILE: Main.kt

operator fun String.getValue(receiver: Any?, property: Any): String =
    runLogged("get($this);") { this }

val testO by runLogged("O;") { "O" }
val testK by runLogged("K;") { "K" }
val testOK = runLogged("OK;") { testO + testK }

fun box(): String =
    if (log == "O;tdf(O);K;tdf(K);OK;get(O);get(K);" && testOK == "OK") "OK"
    else "FAIL: $log / $testOK"
