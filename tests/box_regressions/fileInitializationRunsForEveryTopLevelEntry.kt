// KOTLINC_VERSION: [2.5.0,)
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
    return "OK"
}
