// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// `Vector` and `CopyOnWriteArrayList` do not purely implement `MutableList`, so their elements stay
// platform values and a postfix update keeps one without a check.

import java.util.Vector
import java.util.concurrent.CopyOnWriteArrayList

fun copied(l: CopyOnWriteArrayList<Int>) { l[0]++ }
fun lowered(l: Vector<Long>) { l[0]-- }

fun box(): String {
    val ints = CopyOnWriteArrayList<Int>()
    ints.add(1)
    copied(ints)
    val longs = Vector<Long>()
    longs.add(7L)
    lowered(longs)
    return if (ints[0] == 2 && longs[0] == 6L) "OK" else "element ${ints[0]} ${longs[0]}"
}
