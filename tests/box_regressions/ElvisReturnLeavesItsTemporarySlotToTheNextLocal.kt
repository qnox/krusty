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

suspend fun totals(items: List<Any>): List<Long> = items.mapNotNull { item ->
    val text = item as? String ?: return@mapNotNull null
    val size = text.length.toLong()
    if (size == 4L) return@mapNotNull 5L
    val o = pause("7").let { q -> val r = q.toIntOrNull() ?: return@let 3; val y = r + 1; y * 2 }
    size + o
}

fun box(): String {
    var result = ""
    val block: suspend () -> Unit = {
        result += lengths(listOf("ab", 1, "c")).joinToString(",")
        result += totals(listOf("ab", 1, "wxyz")).joinToString(",", ";")
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (result == "ab2,c1;18,5") "OK" else result
}
