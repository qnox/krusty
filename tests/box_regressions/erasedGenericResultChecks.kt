// FILE: Message.kt
class Message(val text: String)

// FILE: Main.kt
import kotlin.reflect.KFunction
import kotlin.reflect.KFunction0
import kotlin.reflect.KFunction2
import kotlin.reflect.KSuspendFunction1

@Suppress("UNCHECKED_CAST")
private fun <T> readErased(value: Any?): T = value as T

private fun rejectsWrongClass(): Boolean = try {
    val result = readErased<Message>(Any())
    result.text == "unexpected"
} catch (_: ClassCastException) {
    true
}

private fun rejectsWrongNullableScalar(): Boolean = try {
    val result = readErased<Int?>("wrong type")
    result == -1
} catch (_: ClassCastException) {
    true
}

private class Stored<T>(val value: T)

@Suppress("UNCHECKED_CAST")
private fun rejectsWrongStoredClass(): Boolean = try {
    val result = (Stored("wrong type") as Stored<Message>).value
    result.text == "unexpected"
} catch (_: ClassCastException) {
    true
}

private inline fun <T> evaluate(operation: () -> T): T = operation()

private fun localAndCapturedReferences(): String {
    val direct: KFunction0<String> = evaluate {
        fun local(): String = "O"
        ::local
    }
    val prefix = direct()
    val captured: KFunction0<String> = evaluate {
        fun local(): String = prefix + "K"
        ::local
    }
    return captured()
}

private fun rejectsPlainLambda(): Boolean = try {
    val operation: () -> String = { "ordinary lambda" }
    val reference: KFunction0<String> = readErased(operation)
    reference.name == "unexpected"
} catch (_: ClassCastException) {
    true
}

private class Counter(private val base: Int) {
    suspend fun add(value: Int): Int = base + value
}

private fun matchesSuspendReferenceMarkers(): Boolean {
    val reference: Any = Counter(42)::add
    val lambda: Any = suspend { x: Int -> x }
    return reference is KSuspendFunction1<*, *> && reference is KFunction2<*, *, *> &&
        lambda !is KSuspendFunction1<*, *> && lambda !is KFunction2<*, *, *>
}

private val propertyValue = "OK"

private fun holdFunction(operation: () -> String): Any = operation

private fun holdSuspendFunction(operation: suspend (Int) -> String): Any = operation

private fun formatNumber(number: Int): String = number.toString()

private fun hasOnlyReflectiveFunctionMarkers(): Boolean {
    val property = holdFunction(::propertyValue)
    val adapted = holdSuspendFunction(::formatNumber)
    return property !is KFunction<*> && adapted !is KSuspendFunction1<*, *>
}

fun box(): String {
    if (!hasOnlyReflectiveFunctionMarkers()) return "non-reflective callable has function markers"
    if (!matchesSuspendReferenceMarkers()) return "suspend callable markers differ"
    if (localAndCapturedReferences() != "OK") return "callable reference rejected"
    if (!rejectsPlainLambda()) return "ordinary lambda accepted as KFunction0"
    if (!rejectsWrongStoredClass()) return "missing stored class check"
    if (!rejectsWrongClass()) return "missing class check"
    if (!rejectsWrongNullableScalar()) return "missing nullable scalar check"
    if (readErased<Message>(Message("OK")).text != "OK") return "valid class rejected"
    if (readErased<Int?>(42) != 42) return "valid scalar rejected"
    if (readErased<Int?>(null) != null) return "null rejected"
    return "OK"
}
