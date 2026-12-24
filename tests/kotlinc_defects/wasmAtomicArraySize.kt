// WITH_ATOMICFU
import kotlinx.atomicfu.AtomicBooleanArray
import kotlinx.atomicfu.AtomicIntArray
import kotlinx.atomicfu.AtomicLongArray
import kotlinx.atomicfu.atomicArrayOfNulls

class Sized(size: Int) {
    private val ints = AtomicIntArray(size)
    private val longs = AtomicLongArray(size + 1)
    private val flags = AtomicBooleanArray(2)
    private val names = atomicArrayOfNulls<String>(size * 2)

    fun sizes(): String {
        ints[ints.size - 1].value = 4
        return "${ints.size} ${longs.size} ${flags.size} ${names.size} ${ints[2].value}"
    }
}

fun box(): String = Sized(3).sizes()
