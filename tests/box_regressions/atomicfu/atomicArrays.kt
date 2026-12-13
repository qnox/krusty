// WITH_STDLIB
// WITH_ATOMICFU
// A class's atomic arrays of every kind and every operation on their elements: AtomicIntArray,
// AtomicLongArray, AtomicBooleanArray and atomicArrayOfNulls, whose elements start at null, read
// and updated in place, through atomicfu's loop and update functions and through an inline atomic
// extension. kotlinc's atomicfu plugin lowers each to its platform's atomic array (on the JVM,
// java.util.concurrent.atomic's AtomicIntegerArray, AtomicLongArray and AtomicReferenceArray).
// FILE: atomicArrays.kt
import kotlinx.atomicfu.AtomicBooleanArray
import kotlinx.atomicfu.AtomicInt
import kotlinx.atomicfu.AtomicIntArray
import kotlinx.atomicfu.AtomicLongArray
import kotlinx.atomicfu.AtomicRef
import kotlinx.atomicfu.atomicArrayOfNulls
import kotlinx.atomicfu.getAndUpdate
import kotlinx.atomicfu.loop
import kotlinx.atomicfu.update
import kotlinx.atomicfu.updateAndGet

class Item(val name: String)

class Slots(size: Int) {
    private val ints = AtomicIntArray(size)
    private val longs = AtomicLongArray(4)
    private val flags = AtomicBooleanArray(3)
    private val names = atomicArrayOfNulls<String>(size)
    private val items = atomicArrayOfNulls<Item?>(2)

    fun ints(): String {
        if (ints[0].value != 0) return "initial ${ints[0].value}"
        ints[0].value = 5
        ints[1].lazySet(7)
        if (ints[0].value + ints[1].value != 12) return "set"
        if (!ints[0].compareAndSet(5, 6) || ints[0].compareAndSet(5, 9)) return "compareAndSet"
        if (ints[1].getAndSet(3) != 7) return "getAndSet"
        if (ints[1].getAndAdd(4) != 3 || ints[1].addAndGet(-2) != 5) return "add"
        if (ints[2].getAndIncrement() != 0 || ints[2].incrementAndGet() != 2) return "increment"
        if (ints[2].getAndDecrement() != 2 || ints[2].decrementAndGet() != 0) return "decrement"
        var index = 0
        ints[index++].incrementAndGet()
        if (index != 1 || ints[0].value != 7) return "index once"
        return "OK"
    }

    fun longs(): String {
        longs[3].value = 8924920024888888848L
        if (longs[3].getAndAdd(100000000000000000L) != 8924920024888888848L) return "getAndAdd"
        if (longs[3].value != 9024920024888888848L) return "value ${longs[3].value}"
        if (longs[0].incrementAndGet() != 1L || longs[0].getAndDecrement() != 1L) return "step"
        if (!longs[1].compareAndSet(0L, -1L) || longs[1].getAndSet(2L) != -1L) return "exchange"
        if (longs[1].addAndGet(3L) != 5L || longs[1].decrementAndGet() != 4L) return "add"
        longs[2].lazySet(6L)
        if (longs[2].getAndIncrement() != 6L || longs[2].value != 7L) return "lazySet"
        return "OK"
    }

    fun flags(): String {
        if (flags[1].value) return "initial"
        if (!flags[1].compareAndSet(false, true) || flags[1].compareAndSet(false, true)) return "compareAndSet"
        flags[0].lazySet(true)
        if (flags[2].getAndSet(true)) return "getAndSet"
        if (!(flags[0].value && flags[1].value && flags[2].value)) return "all set"
        flags[0].value = false
        if (flags[0].value) return "cleared"
        return "OK"
    }

    fun names(): String {
        if (names[0].value != null) return "initial"
        names[0].value = "a"
        if (names[0].value != "a") return "set"
        if (names[1].getAndSet("b") != null) return "getAndSet"
        val current = names[1].value
        if (!names[1].compareAndSet(current, "c") || names[1].value != "c") return "compareAndSet"
        names[2].lazySet("d")
        if (names[2].value?.length != 1) return "lazySet"
        return "OK"
    }

    fun items(): String {
        val first = Item("first")
        val second = Item("second")
        if (!items[0].compareAndSet(null, first)) return "from null"
        // A reference element is compared by identity.
        if (items[0].compareAndSet(Item("first"), second)) return "identity"
        if (items[0].getAndSet(second) !== first) return "getAndSet"
        if (items[0].value?.name != "second" || items[1].value != null) return "read"
        return "OK"
    }

    fun take(index: Int, limit: Int): Int {
        ints[index].loop { current ->
            if (current >= limit) return -1
            if (ints[index].compareAndSet(current, current + 1)) return current
        }
    }

    fun rename(index: Int, suffix: String) = names[index].update { (it ?: "") + suffix }
    fun bump(index: Int): Long = longs[index].getAndUpdate { it + 2 }
    fun grow(index: Int): Long = longs[index].updateAndGet { it * 3 }
    fun named(index: Int): String? = names[index].value

    fun advance(index: Int, delta: Int): Int = ints[index].advance(delta)
    fun swap(index: Int, next: String): String? = names[index].exchange(next)
}

private inline fun AtomicInt.advance(delta: Int): Int {
    while (true) {
        val current = value
        if (compareAndSet(current, current + delta)) return current + delta
    }
}

private inline fun <T> AtomicRef<T>.exchange(next: T): T {
    while (true) {
        val current = value
        if (compareAndSet(current, next)) return current
    }
}

fun box(): String {
    val slots = Slots(5)
    slots.ints().let { if (it != "OK") return "ints: $it" }
    slots.longs().let { if (it != "OK") return "longs: $it" }
    slots.flags().let { if (it != "OK") return "flags: $it" }
    slots.names().let { if (it != "OK") return "names: $it" }
    slots.items().let { if (it != "OK") return "items: $it" }
    if (slots.take(3, 2) != 0 || slots.take(3, 2) != 1 || slots.take(3, 2) != -1) return "take"
    slots.rename(3, "x")
    slots.rename(3, "y")
    if (slots.named(3) != "xy") return "rename ${slots.named(3)}"
    if (slots.bump(2) != 7L || slots.grow(2) != 27L) return "update"
    if (slots.advance(4, 3) != 3 || slots.advance(4, 4) != 7) return "advance"
    if (slots.swap(4, "p") != null || slots.swap(4, "q") != "p") return "swap"
    return "OK"
}
