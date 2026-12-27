// FILE: Lib.kt
class Controller { var result = "" }
suspend fun lock(owner: Controller) { owner.result += "L" }
fun unlock(owner: Controller) { owner.result += "U" }
public suspend inline fun doInline(owner: Controller, action: () -> Unit): Unit {
    lock(owner); try { return action() } finally { unlock(owner) } }

// FILE: Main.kt
import kotlin.coroutines.*

fun builder(block: suspend Controller.() -> Unit): String {
    val controller = Controller()
    block.startCoroutine(controller, Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return controller.result
}

fun box(): String {
    val value = builder { doInline(this) {} }
    return if (value == "LU") "OK" else "FAIL:$value"
}
