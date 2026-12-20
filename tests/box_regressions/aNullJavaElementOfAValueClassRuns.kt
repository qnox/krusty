// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.

OPTIONAL_JVM_INLINE_ANNOTATION value class Meters(val amount: Int) { fun plusOne(): Int = amount + 1 }
OPTIONAL_JVM_INLINE_ANNOTATION value class Label(val text: String) { fun shout(): String = text + "!" }
fun safeCall(values: java.util.ArrayList<Meters?>): Int? = values[0]?.plusOne()
fun elvis(values: java.util.ArrayList<Meters?>): Int = values[0]?.amount ?: 7
fun stored(values: java.util.ArrayList<Meters?>): Meters? { val first = values[0]; return first }
fun label(values: java.util.ArrayList<Label?>): String? = values.get(0)?.shout()
fun box(): String {
    val missing = java.util.ArrayList<Meters?>().also { it.add(null) }
    if (safeCall(missing) != null || elvis(missing) != 7 || stored(missing) != null) return "null"
    val present = java.util.ArrayList<Meters?>().also { it.add(Meters(2)) }
    if (safeCall(present) != 3 || elvis(present) != 2 || stored(present) != Meters(2)) return "value"
    val labels = java.util.ArrayList<Label?>().also { it.add(null) }
    if (label(labels) != null) return "label"
    labels[0] = Label("hi")
    return if (label(labels) == "hi!") "OK" else "label value"
}
