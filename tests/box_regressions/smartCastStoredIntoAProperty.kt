// A smart-cast value stored into a property is kotlinc's implicit cast, which the property's slot
// materializes at its own declared type: `body = value` writes the value as it is, with no cast to
// the smart-cast type first. A source of an erased type, a type parameter, and a reified one
// stand beside a plain `Any`.
class Holder {
    var body: Any = ""
    var text: String = ""
}

fun fromAny(value: Any, holder: Holder) {
    if (value is String) holder.body = value
}

fun <T> fromGeneric(value: T, holder: Holder) {
    when (value) {
        is String -> holder.body = value
        else -> {}
    }
}

inline fun <reified T> fromReified(value: T, holder: Holder) {
    when (value) {
        is String -> holder.body = value
        else -> {}
    }
}

fun intoString(value: Any, holder: Holder) {
    if (value is String) holder.text = value
}

var top: Any = 1
private var privateTop: CharSequence = ""

fun intoTopLevel(value: Any) {
    if (value is String) {
        top = value
        privateTop = value
    }
}

class Backed {
    var body: Any = 1
        set(value) {
            if (value is String) field = value
        }
}

object Held {
    var body: Any = 1

    fun store(value: Any) {
        if (value is String) body = value
    }
}

fun box(): String {
    val holder = Holder()
    fromAny("any", holder)
    if (holder.body != "any") return "any: ${holder.body}"
    fromGeneric("generic", holder)
    if (holder.body != "generic") return "generic: ${holder.body}"
    fromReified("reified", holder)
    if (holder.body != "reified") return "reified: ${holder.body}"
    fromReified(7, holder)
    if (holder.body != "reified") return "int kept: ${holder.body}"
    intoString("typed", holder)
    if (holder.text != "typed") return "typed: ${holder.text}"
    intoTopLevel("top")
    if (top != "top" || privateTop != "top") return "top: $top, $privateTop"
    val backed = Backed()
    backed.body = "backed"
    if (backed.body != "backed") return "backed: ${backed.body}"
    Held.store("held")
    if (Held.body != "held") return "held: ${Held.body}"
    return "OK"
}
