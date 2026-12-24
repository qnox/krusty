// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the field descriptor recorded in kotlin.Metadata (JvmFieldSignature) exists only
// on the JVM.
import kotlin.concurrent.atomics.AtomicInt
import kotlin.concurrent.atomics.AtomicReference
import kotlin.concurrent.atomics.ExperimentalAtomicApi

@OptIn(ExperimentalAtomicApi::class)
class Counter {
    val ticks = AtomicInt(1)
    private val names = AtomicReference<Map<String, Int>>(emptyMap())
    val list = ArrayList<String>()

    fun bump(name: String): Int {
        while (true) {
            val current = names.load()
            val next = (current[name] ?: 0) + 1
            if (names.compareAndSet(current, current + (name to next))) return next
        }
    }
}

@OptIn(ExperimentalAtomicApi::class)
fun box(): String {
    val counter = Counter()
    counter.ticks.store(2)
    if (counter.ticks.load() != 2) return "fail ticks"
    if (counter.bump("a") != 1 || counter.bump("a") != 2) return "fail bump"
    counter.list.add("x")
    return if (counter.list.size == 1) "OK" else "fail list"
}
