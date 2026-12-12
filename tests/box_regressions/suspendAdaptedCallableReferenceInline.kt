import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED

interface FlowCollector<in T> {
    suspend fun emit(value: T)
}

interface Flow<out T> {
    suspend fun collect(collector: FlowCollector<T>)
}

fun <T> flowOfValue(value: T): Flow<T> = object : Flow<T> {
    override suspend fun collect(collector: FlowCollector<T>) {
        collector.emit(value)
    }
}

inline fun <T, R> Flow<T>.unsafeTransform(
    crossinline transform: suspend FlowCollector<R>.(value: T) -> Unit
): Flow<R> = object : Flow<R> {
    override suspend fun collect(collector: FlowCollector<R>) {
        this@unsafeTransform.collect(object : FlowCollector<T> {
            override suspend fun emit(value: T) {
                collector.transform(value)
            }
        })
    }
}

inline fun <T, R> Flow<T>.map(
    crossinline transform: suspend (value: T) -> R
): Flow<R> = unsafeTransform { value -> emit(transform(value)) }

sealed interface UiState {
    data class Success(val items: List<String>) : UiState
}

class WithDefault(val item: String, val tag: String = "d")

class Formatter(val prefix: String) {
    fun format(state: UiState): String = when (state) {
        is UiState.Success -> prefix + state.items.joinToString(":")
    }
}

fun renderState(state: UiState): String = when (state) {
    is UiState.Success -> state.items.joinToString(":")
}

class ViewModel(source: Flow<List<String>>, formatter: Formatter) {
    val state: Flow<UiState> = source.map<List<String>, UiState>(UiState::Success)
    val labels: Flow<String> = state.map(::renderState)
    val formatted: Flow<String> = state.map(formatter::format)
}

fun topLevelCtor(source: Flow<List<String>>): Flow<UiState> =
    source.map<List<String>, UiState>(UiState::Success)

fun topLevelDefaultCtor(items: Flow<String>): Flow<WithDefault> =
    items.map(::WithDefault)

fun <T> runBlockingOnce(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    val starter: suspend () -> T = block
    @Suppress("UNCHECKED_CAST")
    val f = starter as (Continuation<T>) -> Any?
    val cont = object : Continuation<T> {
        override val context: CoroutineContext get() = EmptyCoroutineContext
        override fun resumeWith(result: Result<T>) {
            outcome = result
        }
    }
    val res = f(cont)
    if (res !== COROUTINE_SUSPENDED) {
        @Suppress("UNCHECKED_CAST")
        return res as T
    }
    return outcome!!.getOrThrow()
}

fun <T> collectSingle(flow: Flow<T>): T {
    var captured: T? = null
    runBlockingOnce {
        flow.collect(object : FlowCollector<T> {
            override suspend fun emit(value: T) {
                captured = value
            }
        })
    }
    @Suppress("UNCHECKED_CAST")
    return captured as T
}

fun box(): String {
    val source = flowOfValue(listOf("a", "b"))
    val vm = ViewModel(source, Formatter("fmt:"))
    val vmState = collectSingle(vm.state)
    if (vmState != UiState.Success(listOf("a", "b"))) return "vm-state: $vmState"
    val vmLabel = collectSingle(vm.labels)
    if (vmLabel != "a:b") return "vm-label: $vmLabel"
    val vmFormatted = collectSingle(vm.formatted)
    if (vmFormatted != "fmt:a:b") return "vm-formatted: $vmFormatted"

    val topState = collectSingle(topLevelCtor(source))
    if (topState != UiState.Success(listOf("a", "b"))) return "top-state: $topState"

    val withDefault = collectSingle(topLevelDefaultCtor(flowOfValue("item")))
    if (withDefault.item != "item" || withDefault.tag != "d") {
        return "with-default: ${withDefault.item}:${withDefault.tag}"
    }

    return "OK"
}
