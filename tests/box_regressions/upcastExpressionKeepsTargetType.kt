open class Base
class Derived : Base(), Marker
interface Marker

fun pick(x: Any?) = "Any?"
fun pick(x: Base) = "Base"
fun pick(x: Marker) = "Marker"
fun pick(x: Derived) = "Derived"
fun pick(x: String?) = "String?"

fun upcasts(derived: Derived, text: String): String {
    val picked = StringBuilder()
    picked.append(pick(derived as Base)).append(',')
    picked.append(pick(derived as Marker)).append(',')
    picked.append(pick(derived as Any)).append(',')
    picked.append(pick(derived as Any?)).append(',')
    picked.append(pick(text as Any?)).append(',')
    picked.append(pick(text as String?))
    return picked.toString()
}

fun smartCast(value: Any): String {
    if (value !is Derived) return "none"
    val picked = StringBuilder()
    picked.append(pick(value as Base)).append(',')
    picked.append(pick(value)).append(',')
    picked.append(pick(value as Any)).append(',')
    picked.append(pick(value as Marker))
    return picked.toString()
}

fun afterCast(derived: Derived): String {
    val base = derived as Base
    val hash = (derived as Base).hashCode() == derived.hashCode()
    val text = (derived as Base).toString() == derived.toString()
    return pick(base) + "," + pick(derived) + "," + hash + "," + text
}

fun box(): String {
    val first = upcasts(Derived(), "s")
    if (first != "Base,Marker,Any?,Any?,Any?,String?") return "upcasts: $first"
    val second = smartCast(Derived())
    if (second != "Base,Derived,Any?,Marker") return "smart cast: $second"
    val third = afterCast(Derived())
    if (third != "Base,Derived,true,true") return "after cast: $third"
    return "OK"
}
