// A secondary constructor delegates with named arguments written on their own lines out of source
// order, to super(...) and to this(...): the arguments run in source order and arrive in the
// parameters they name, and the constructors' line tables are kotlinc's.
// MODULE: lib
open class Base(val first: Int, val second: Int, val third: Int)

class Derived : Base {
    constructor(log: StringBuilder, x: Int) : super(
        third = note(log, "t", x + 3),
        first = note(log, "f", x + 1),
        second = note(log, "s", x + 2),
    )
}

class Chained(val a: Int, val b: Int, val c: Int) {
    constructor(log: StringBuilder, x: Int) : this(
        c = note(log, "c", x + 3),
        a = note(log, "a", x + 1),
        b = note(log, "b", x + 2),
    )
}

fun note(log: StringBuilder, name: String, value: Int): Int {
    log.append(name)
    return value
}

// MODULE: main(lib)
fun box(): String {
    val superLog = StringBuilder()
    val derived = Derived(superLog, 20)
    if ("${derived.first},${derived.second},${derived.third}|$superLog" != "21,22,23|tfs") return "super"
    val thisLog = StringBuilder()
    val chained = Chained(thisLog, 10)
    if ("${chained.a},${chained.b},${chained.c}|$thisLog" != "11,12,13|cab") return "this"
    return "OK"
}
