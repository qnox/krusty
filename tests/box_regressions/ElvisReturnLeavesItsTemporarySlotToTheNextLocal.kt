// WITH_STDLIB

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend fun pause(label: String): String = label

suspend fun lengths(items: List<Any>): List<String> = items.mapNotNull { item ->
    val text = item as? String ?: return@mapNotNull null
    val size = text.length
    pause("x")
    text + size
}

fun box(): String {
    var result = ""
    val block: suspend () -> Unit = {
        result += lengths(listOf("ab", 1, "c")).joinToString(",")
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (result == "ab2,c1") "OK" else result
}
