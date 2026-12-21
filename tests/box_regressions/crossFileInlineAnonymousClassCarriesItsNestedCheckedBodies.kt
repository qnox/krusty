// FILE: Library.kt

interface Action { fun run() }

inline fun action(crossinline body: () -> Unit): Action = object : Action {
    override fun run() = body()
}
// FILE: Consumer.kt

fun box(): String {
    var result = "FAIL"
    val action = action { result = "OK" }
    action.run()
    return result
}
