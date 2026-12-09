// A functional interface declares a property with a default getter and setter in one file; a lambda
// of another file converted to it answers them.

// FILE: a.kt
fun box(): String {
    val action = Action { "O" }
    action.tag = "K"
    if (action.label != "default") return "Fail default: ${action.label}"
    return action.run() + action.tag
}

// FILE: b.kt
var recorded: String = ""

fun interface Action {
    fun run(): String
    val label: String get() = "default"
    var tag: String
        get() = recorded
        set(value) {
            recorded = value
        }
}
