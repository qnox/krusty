// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the predefined JDK nullability enhances Java classes that only the JVM reference
// compiler can resolve.
// WITH_STDLIB
// kotlinc enhances a Java override with the predefined nullability of the JDK declaration it
// overrides, so the lambda handed to `ConcurrentHashMap.computeIfAbsent` or `ArrayList.removeIf`
// guards its parameter and the call result is checked.
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

class Registry {
    private val counts = ConcurrentHashMap<String, AtomicInteger>()
    private val names = ArrayList<String>()

    fun next(org: String): Int = counts.computeIfAbsent(org) { AtomicInteger(0) }.incrementAndGet()

    fun add(name: String) {
        names.add(name)
    }

    fun dropEmpty(): Int {
        names.removeIf { it.isEmpty() }
        return names.size
    }
}

fun box(): String {
    val registry = Registry()
    if (registry.next("a") != 1) return "first"
    if (registry.next("a") != 2) return "second"
    registry.add("x")
    registry.add("")
    if (registry.dropEmpty() != 1) return "dropEmpty"
    return "OK"
}
