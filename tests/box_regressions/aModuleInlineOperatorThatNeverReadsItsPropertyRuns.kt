// A current-module inline operator that never reads its property is passed `null`, so the
// property takes no slot, while one that reads it keeps its slot. Only a local delegated
// property's convention call is expanded in the module today, and its accessors are not yet
// lifted like kotlinc's, so this runs the code rather than comparing its bytes.

import kotlin.reflect.KProperty

class Quiet(val stored: Int)
inline operator fun Quiet.getValue(owner: Any?, property: KProperty<*>): Int = stored

class Loud(val stored: Int)
inline operator fun Loud.getValue(owner: Any?, property: KProperty<*>): Int =
    stored + property.name.length

fun box(): String {
    val silent by Quiet(1)
    val named by Loud(2)
    return if (silent + named == 8) "OK" else "fail"
}
