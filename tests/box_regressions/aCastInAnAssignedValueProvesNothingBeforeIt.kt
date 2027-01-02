// A value assigned with an operator is read left to right: a cast in its right operand proves
// nothing for the calls written before it, whatever the assignment writes to.
fun kind(value: Any?): String = "any "

fun kind(value: String): String = "string "

class Holder {
    var text = ""
    val texts = arrayOf("")
    val self: Holder? get() = this
}

var top = ""

fun local(x: Any?): String {
    var s = ""
    s = kind(x) + (x as String)
    return s + kind(x)
}

fun compound(x: Any?): String {
    var s = ""
    s += kind(x) + (x as String)
    return s + kind(x)
}

fun number(x: Any?): Int {
    var n = 1
    n += (x as Int)
    return n
}

fun member(h: Holder, x: Any?): String {
    h.text = kind(x) + (x as String)
    return h.text + kind(x)
}

fun safeMember(h: Holder, x: Any?): String {
    h.self?.text = kind(x) + (x as String)
    return h.text
}

fun element(h: Holder, x: Any?): String {
    h.texts[0] = kind(x) + (x as String)
    return h.texts[0] + kind(x)
}

class Slots {
    var last = ""
    operator fun set(index: String, value: String) {
        last = index + value
    }
}

fun operator(slots: Slots, x: Any?): String {
    slots[kind(x)] = kind(x) + (x as String)
    return slots.last + kind(x)
}

fun inPlace(texts: MutableList<String>, x: Any?): String {
    texts += kind(x) + (x as String)
    return texts[0] + kind(x)
}

fun topLevel(x: Any?): String {
    top = kind(x) + (x as String)
    return top + kind(x)
}

fun box(): String {
    if (local("x") != "any xstring ") return "local " + local("x")
    if (compound("x") != "any xstring ") return "compound " + compound("x")
    if (number(2) != 3) return "number"
    if (member(Holder(), "x") != "any xstring ") return "member " + member(Holder(), "x")
    if (safeMember(Holder(), "x") != "any x") return "safe " + safeMember(Holder(), "x")
    if (element(Holder(), "x") != "any xstring ") return "element " + element(Holder(), "x")
    if (operator(Slots(), "x") != "any any xstring ") return "operator " + operator(Slots(), "x")
    if (inPlace(mutableListOf(), "x") != "any xstring ") return "in place"
    if (topLevel("x") != "any xstring ") return "top " + topLevel("x")
    return "OK"
}
