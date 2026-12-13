// A statement `if` whose arms are a postfix update and a `+=` on an `Int` local joins them as
// `Any`: kotlinc's `iinc` arm leaves the updated local as its value, so the join boxes and pops
// it and the bytecode is just the two `iinc`s.
fun postfixThenCompound(start: Int): Int {
    var i = start
    if (i == 0) i++ else i += 2
    return i
}

fun compoundThenPostfix(start: Int): Int {
    var i = start
    if (i == 0) i += 2 else i++
    return i
}

fun otherLocal(start: Int): Int {
    var i = start
    var s = 0
    if (i == 0) i++ else s -= 2
    return i + s
}

fun switchArms(start: Int): Int {
    var i = start
    when (i) {
        0 -> i += 2
        else -> i++
    }
    return i
}

fun multiCaseSwitch(k: Int, start: Int): Int {
    var i = start
    var s = 0
    when (k) {
        0 -> i++
        1 -> i += 2
        else -> s -= 1
    }
    return i + s
}

fun box(): String {
    if (postfixThenCompound(0) != 1) return "postfix then compound, then ${postfixThenCompound(0)}"
    if (postfixThenCompound(5) != 7) return "postfix then compound, else ${postfixThenCompound(5)}"
    if (compoundThenPostfix(0) != 2) return "compound then postfix, then ${compoundThenPostfix(0)}"
    if (compoundThenPostfix(5) != 6) return "compound then postfix, else ${compoundThenPostfix(5)}"
    if (otherLocal(0) != 1) return "other local, then ${otherLocal(0)}"
    if (otherLocal(5) != 3) return "other local, else ${otherLocal(5)}"
    if (switchArms(0) != 2) return "switch, first ${switchArms(0)}"
    if (switchArms(5) != 6) return "switch, else ${switchArms(5)}"
    if (multiCaseSwitch(0, 5) != 6) return "multi switch, postfix ${multiCaseSwitch(0, 5)}"
    if (multiCaseSwitch(1, 5) != 7) return "multi switch, compound ${multiCaseSwitch(1, 5)}"
    if (multiCaseSwitch(2, 5) != 4) return "multi switch, else ${multiCaseSwitch(2, 5)}"
    return "OK"
}
