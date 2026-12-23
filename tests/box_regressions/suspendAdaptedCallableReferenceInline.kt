import kotlin.coroutines.*

sealed interface UiState {
    data class Success(val items: List<String>) : UiState
}

class WithDefault(val item: String, val tag: String = "d")

suspend fun viaCtor(items: List<String>): UiState = run1(items, UiState::Success)
suspend fun viaDefault(item: String): WithDefault = run1(item, ::WithDefault)

suspend inline fun <T, R> run1(value: T, transform: suspend (T) -> R): R = transform(value)

fun <T> runOnce(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

fun box(): String {
    val s = runOnce { viaCtor(listOf("a", "b")) }
    if (s != UiState.Success(listOf("a", "b"))) return "ctor: $s"
    val d = runOnce { viaDefault("item") }
    if (d.item != "item" || d.tag != "d") return "default: ${d.item}:${d.tag}"
    return "OK"
}
