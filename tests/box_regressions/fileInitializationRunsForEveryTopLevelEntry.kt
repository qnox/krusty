// FIX_KOTLINC_DEFECTS: WasmLambdaRunInitializesItsFile
// kotlinc-wasm before 2.5 also initializes a file when a lambda declared in it runs (KT-91167); the
// quirk is the `WasmLambdaRunInitializesItsFile` entry of tests/kotlinc_defects_e2e.rs. The JVM and
// kotlinc-native initialize a file only on top-level access.
// FILE: log.kt
var l = ""

fun log(a: String) {
    l += a + ";"
}

// FILE: members.kt
val membersInitialized = run {
    log("members")
    1
}

fun touch() {}

class Runner {
    fun run() = touch()
}

// FILE: receivers.kt
val receiversInitialized = run {
    log("receivers")
    1
}

val String.answer: Int get() = 42

// FILE: references.kt
val referencesInitialized = run {
    log("references")
    1
}

fun referenced() {}

// FILE: main.kt
fun box(): String {
    val runner = Runner()
    if (l != "") return "constructing initialized the file: $l"

    runner.run()
    if (l != "members;") return "a call from a member: $l"
    runner.run()
    if (l != "members;") return "second call from a member: $l"

    if ("x".answer != 42) return "extension property"
    if (l != "members;receivers;") return "an extension property read: $l"

    val reference = ::referenced
    if (l != "members;receivers;") return "creating a reference: $l"
    reference()
    if (l != "members;receivers;references;") return "invoking a reference: $l"
    return "OK"
}
