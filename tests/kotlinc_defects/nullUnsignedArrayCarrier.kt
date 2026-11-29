@file:OptIn(ExperimentalUnsignedTypes::class)

@Suppress("UNCHECKED_CAST")
private fun <T> unchecked(value: Any?): T = value as T

private fun isNull(value: Any?): Boolean = value == null

fun box(): String = try {
    val storage: IntArray = unchecked(null)
    val unsigned = storage.asUIntArray()
    if (isNull(unsigned) && isNull(unsigned.asIntArray())) "null carrier" else "non-null carrier"
} catch (_: NullPointerException) {
    "NullPointerException"
}
