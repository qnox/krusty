// TARGET_BACKEND: JVM_IR, NATIVE
// PLATFORM-SPECIFIC: kotlinc-wasm answers an unchecked generic read of the wrong box with an engine
// trap ("illegal cast") that no program can catch, not a ClassCastException, so Wasm is outside this program.
// An unchecked cast leaves a String where the site expects a primitive. Reading it as that
// primitive is a ClassCastException on every platform, never the payload of the wrong box.

@Suppress("UNCHECKED_CAST")
fun <T> polluted(value: Any?): List<T> = arrayListOf<Any?>(value) as List<T>

fun failsWithClassCast(read: () -> Any?): Boolean =
    try {
        read()
        false
    } catch (e: ClassCastException) {
        true
    }

fun box(): String {
    val text = "a"
    val bad = mutableListOf<String>()
    if (!failsWithClassCast { polluted<Int>(text)[0] + 1 }) bad += "Int"
    if (!failsWithClassCast { polluted<Long>(text)[0] + 1L }) bad += "Long"
    if (!failsWithClassCast { polluted<Double>(text)[0] + 1.0 }) bad += "Double"
    if (!failsWithClassCast { polluted<Float>(text)[0] + 1f }) bad += "Float"
    if (!failsWithClassCast { !polluted<Boolean>(text)[0] }) bad += "Boolean"
    if (!failsWithClassCast { polluted<Char>(text)[0] + 1 }) bad += "Char"
    if (!failsWithClassCast { polluted<Byte>(text)[0] + 1 }) bad += "Byte"
    if (!failsWithClassCast { polluted<Short>(text)[0] + 1 }) bad += "Short"
    if (!failsWithClassCast { polluted<UInt>(text)[0] + 1u }) bad += "UInt"
    if (!failsWithClassCast { polluted<Int>(text).map { it + 1 } }) bad += "map"
    return if (bad.isEmpty()) "OK" else "no ClassCastException for: $bad"
}
