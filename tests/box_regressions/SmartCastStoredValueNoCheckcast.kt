// A smart-cast value stored into a declaration is cast only where the declared type needs it, and
// then to the declared type.
class Holder {
    var text: String = ""
    var any: Any = ""
    var sequence: CharSequence = ""

    fun own(x: Any) {
        if (x is String) any = x
    }
}

var top: Any = ""
var topText = ""

fun initializer(x: Any): Any {
    if (x is String) {
        val y: Any = x
        return y
    }
    return ""
}

fun assigned(x: Any): Any {
    var y: Any = ""
    if (x is String) y = x
    return y
}

fun captured(x: Any): Any {
    var y: Any = ""
    val store = {
        if (x is String) y = x
    }
    store()
    return y
}

fun topLevel(x: Any) {
    if (x is String) {
        top = x
        topText = x
    }
}

fun member(x: Any, holder: Holder) {
    if (x is String) {
        holder.any = x
        holder.sequence = x
    }
}

fun member2(x: Any, holder: Holder) {
    if (x is String) holder.text = x
}

fun alreadyFits(x: CharSequence, holder: Holder) {
    if (x is String) {
        holder.sequence = x
        holder.any = x
    }
}

fun box(): String {
    val holder = Holder()
    if (initializer("a") != "a") return "initializer"
    if (assigned("b") != "b") return "assigned"
    if (captured("c") != "c") return "captured"
    topLevel("d")
    if (top != "d" || topText != "d") return "topLevel"
    member("e", holder)
    if (holder.any != "e" || holder.sequence != "e") return "member"
    member2("f", holder)
    if (holder.text != "f") return "member2"
    alreadyFits("g", holder)
    if (holder.any != "g" || holder.sequence != "g") return "alreadyFits"
    holder.own("h")
    if (holder.any != "h") return "own"
    return "OK"
}
