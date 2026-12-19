// WITH_STDLIB
// MODULE: lib
// FILE: MiniFlow.kt
package lib

interface MiniFlow<out T> {
    suspend fun produce(): T
}

fun <T> flowOfValue(value: T): MiniFlow<T> = object : MiniFlow<T> {
    override suspend fun produce(): T = value
}

inline fun <T, R> MiniFlow<T>.myMap(
    crossinline transform: suspend (value: T) -> R,
): MiniFlow<R> = object : MiniFlow<R> {
    override suspend fun produce(): R = transform(this@myMap.produce())
}

// MODULE: main(lib)
// FILE: Main.kt
import lib.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

sealed interface UiState {
    data class Success(val label: String) : UiState
}

class Outer(val prefix: String) {
    inner class Inner(val suffix: String) {
        fun render(): String = "$prefix:$suffix"
    }
}

class ViewModel(source: MiniFlow<String>, outer: Outer) {
    val stateFlow: MiniFlow<UiState.Success> = source.myMap(UiState::Success)
    val innerFlow: MiniFlow<Outer.Inner> = source.myMap(outer::Inner)
}

private fun <T> runBlockingOnce(block: suspend () -> T): T {
    var result: T? = null
    suspend {
        result = block()
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result!!
}

fun box(): String {
    val vm = ViewModel(flowOfValue("ok"), Outer("p"))
    val state = runBlockingOnce { vm.stateFlow.produce() }
    val inner = runBlockingOnce { vm.innerFlow.produce() }
    return if (state == UiState.Success("ok") && inner.render() == "p:ok") {
        "OK"
    } else {
        "FAIL:$state:${inner.render()}"
    }
}
