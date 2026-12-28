// `&&` and `||` whose later operand leaves the function: the target an earlier operand already
// jumps to is still reached, and the code after the condition is not.
fun orLeaves(a: Boolean): String {
    if (a || return "left") return "then"
    return "after"
}

fun andLeaves(a: Boolean): String {
    if (a && return "left") return "then" else return "else"
}

fun nested(a: Boolean, b: Boolean): String {
    if ((a || b) && (b || return "left")) return "then"
    return "after"
}

fun whileLeaves(n: Int): String {
    var i = 0
    while (i < n || return "left $i") i++
    return "unreachable"
}

fun box(): String {
    if (orLeaves(true) != "then") return "or true"
    if (orLeaves(false) != "left") return "or false"
    if (andLeaves(false) != "else") return "and false"
    if (andLeaves(true) != "left") return "and true"
    if (nested(true, false) != "left") return "nested tf"
    if (nested(false, true) != "then") return "nested ft"
    if (nested(false, false) != "after") return "nested ff"
    if (whileLeaves(3) != "left 3") return "while"
    return "OK"
}
