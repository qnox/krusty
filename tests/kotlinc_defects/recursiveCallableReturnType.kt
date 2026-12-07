// WITH_REFLECT

import kotlin.reflect.KFunction1
import kotlin.reflect.KTypeParameter

private fun <T : Comparable<T>> identity(value: T): T = value

fun box(): String {
    val reference: KFunction1<Int, Int> = ::identity
    return try {
        val parameter = reference.returnType.classifier as KTypeParameter
        if (parameter.name != "T") return "wrong parameter"
        if (parameter.upperBounds.single().classifier != Comparable::class) return "wrong bound"
        "OK"
    } catch (failure: IllegalStateException) {
        failure.message ?: "missing message"
    }
}
