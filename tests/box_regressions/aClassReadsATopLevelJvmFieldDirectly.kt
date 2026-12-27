// TARGET_BACKEND: JVM
// WITH_STDLIB
// PLATFORM-SPECIFIC: `@JvmField` is a JVM storage decision: the property has a field and no accessor.

@JvmField internal val EMPTY: Array<String> = arrayOf()

class Holder(val value: String?) {
    fun lower(): Array<String> = value?.let { arrayOf(it) } ?: EMPTY
    fun direct(): Array<String> = EMPTY
}

fun box(): String = if (Holder(null).lower().size + Holder(null).direct().size + Holder("a").lower().size + Inside.size() + spliced() == 1 && Writer().bump() == 3 && Writer().later()() == 3) "OK" else "no"

@JvmField var COUNTER: Int = 1

class Writer {
    fun bump(): Int { COUNTER += 1; COUNTER = COUNTER + 1; return COUNTER }
    fun later(): () -> Int = { COUNTER }
}

object Inside { fun size() = EMPTY.size }

internal inline fun spliced(): Int = EMPTY.size
