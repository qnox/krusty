// MODULE: lib
// FILE: Holder.kt
package fixture.holder

interface Holder<T> {
    var value: T
    fun subscribers(): Int
}


internal abstract class AbstractSlot<F> {
    var owner: F? = null
}

internal abstract class AbstractShared<S : AbstractSlot<*>> {
    protected var slots: Array<S?>? = null
    protected var count = 0

    protected abstract fun createSlot(): S

    protected abstract fun createSlotArray(size: Int): Array<S?>

    protected fun allocateSlot(): S {
        val current = slots ?: createSlotArray(2).also { slots = it }
        val slot = createSlot()
        current[count] = slot
        count++
        return slot
    }

    protected fun freeSlot(slot: S) {
        count--
    }
}


private val NONE = Any()

internal val NULL = Any()

private class HolderSlot : AbstractSlot<HolderImpl<*>>()

private class HolderImpl<T>(initial: Any) : AbstractShared<HolderSlot>(), Holder<T> {
    private var state: Any = initial

    @Suppress("UNCHECKED_CAST")
    override var value: T
        get() = (if (state === NULL) null else state) as T
        set(next) {
            state = next ?: NULL
        }

    override fun subscribers(): Int {
        val slot = allocateSlot()
        val seen = slots?.size ?: 0
        freeSlot(slot)
        return seen + count + if (state === NONE) 100 else 0
    }

    override fun createSlot(): HolderSlot = HolderSlot()

    override fun createSlotArray(size: Int): Array<HolderSlot?> = arrayOfNulls(size)
}

@Suppress("FunctionName")
fun <T> Holder(value: T): Holder<T> = HolderImpl(value ?: NULL)

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.holder

fun box(): String {
    val text = Holder<String?>("a")
    if (text.value != "a") return "initial value"
    text.value = null
    if (text.value != null) return "null value"
    text.value = "b"
    if (text.value != "b") return "assigned value"
    if (text.subscribers() != 2) return "inherited protected members"
    return "OK"
}
