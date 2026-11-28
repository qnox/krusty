// WITH_STDLIB
// WITH_ATOMICFU
// A class's reference atomics and every operation on them: a nullable one starting at null, a
// non-null one, one of an interface type compared by identity, and one of the class's own type
// parameter. kotlinc's atomicfu plugin lowers each to its platform's reference atomic (on the JVM,
// a volatile Object field and a static AtomicReferenceFieldUpdater, whose reads are cast back).
// FILE: referenceAtomics.kt
package references

import kotlinx.atomicfu.atomic

interface Handle {
    fun id(): Int
}

class Named(private val id: Int) : Handle {
    override fun id(): Int = id
}

class Holder {
    private val name = atomic<String?>(null)
    private val label = atomic("start")
    private val handle = atomic<Handle?>(null)

    fun name(): String? = name.value
    fun rename(next: String?): String? = name.getAndSet(next)
    fun storeName(next: String) {
        name.value = next
    }
    fun storeNameLazily(next: String) {
        name.lazySet(next)
    }

    fun label(): String = label.value
    fun relabel(next: String): Boolean = label.compareAndSet(label.value, next)
    fun relabel(expected: String, next: String): Boolean = label.compareAndSet(expected, next)

    fun handle(): Handle? = handle.value
    fun swap(expected: Handle?, next: Handle?): Boolean = handle.compareAndSet(expected, next)
}

class Box<T>(initial: T) {
    private val content = atomic(initial)

    fun get(): T = content.value
    fun replace(next: T): T = content.getAndSet(next)
    fun replace(expected: T, next: T): Boolean = content.compareAndSet(expected, next)
}

fun box(): String {
    val holder = Holder()
    if (holder.name() != null) return "fail: initial name"
    if (holder.rename("a") != null) return "fail: rename a"
    if (holder.rename("b") != "a") return "fail: rename b"
    holder.storeName("c")
    if (holder.name() != "c") return "fail: store"
    holder.storeNameLazily("d")
    if (holder.name() != "d") return "fail: lazy store"
    if (holder.rename(null) != "d") return "fail: rename null"
    if (holder.name() != null) return "fail: cleared name"

    if (holder.label() != "start") return "fail: initial label"
    if (!holder.relabel("next")) return "fail: relabel"
    val equalLabel = StringBuilder().append("ne").append("xt").toString()
    if (holder.relabel(equalLabel, "again")) return "fail: relabel by equality"
    if (holder.label() != "next") return "fail: label ${holder.label()}"

    val first = Named(1)
    val twin = Named(1)
    if (!holder.swap(null, first)) return "fail: first swap"
    if (holder.swap(twin, Named(2))) return "fail: swap by equality"
    if (holder.handle()?.id() != 1) return "fail: handle"
    if (!holder.swap(first, null)) return "fail: swap back"
    if (holder.handle() != null) return "fail: cleared handle"

    val box = Box(3)
    if (box.get() != 3) return "fail: box get"
    if (box.replace(4) != 3) return "fail: box replace"
    if (box.get() != 4) return "fail: box value"
    val handles = Box<Handle>(first)
    if (handles.replace(twin, Named(3))) return "fail: box compare by equality"
    if (!handles.replace(first, twin)) return "fail: box compare"
    if (handles.get() !== twin) return "fail: box handle"
    return "OK"
}
