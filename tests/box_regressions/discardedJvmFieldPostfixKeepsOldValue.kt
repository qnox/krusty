// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmField` exposes the property as a JVM field.

class Step(val value: Int) {
    operator fun inc(): Step = Step(value + 1)
}

class Counter {
    @JvmField
    var field: Step = Step(0)
}

fun incrementField(counter: Counter) {
    counter.field++
}

fun box(): String {
    val counter = Counter()
    incrementField(counter)
    return if (counter.field.value == 1) "OK" else "fail field: ${counter.field.value}"
}
