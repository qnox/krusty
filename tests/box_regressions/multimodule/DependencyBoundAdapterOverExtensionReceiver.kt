// A dependency body holds a reference bound to a value that an extension function takes as its
// receiver, adapted to the function type it is expected at: a result dropped for `Unit`, and a
// default argument filled in. kotlinc builds the adapter from the bound value first, the
// extension receiver it declares, then the regular parameters. On Native and Wasm the body is
// lowered from the library's KLIB, where the reference is a block that declares its adapter.
// MODULE: lib
var log = ""

class Counter(val start: Int)

fun Counter.record(extra: Int): Int {
    log += "r${start + extra};"
    return start + extra
}

fun Counter.shifted(first: Int, second: Int = 100): Int = start + first + second

fun applyUnit(action: (Int) -> Unit, argument: Int) = action(argument)

fun unitAdapted(): String {
    log = ""
    applyUnit(Counter(10)::record, 5)
    return log
}

fun defaultAdapted(): Int {
    val reference: (Int) -> Int = Counter(1)::shifted
    return reference(20)
}

fun counter(): Counter {
    log += "c;"
    return Counter(7)
}

// The bound value is evaluated once, when the reference is built.
fun builtOnce(): String {
    log = ""
    val reference: (Int) -> Int = counter()::shifted
    reference(1)
    reference(2)
    return log
}

// MODULE: main(lib)
fun box(): String {
    if (unitAdapted() != "r15;") return "unit: ${unitAdapted()}"
    if (defaultAdapted() != 121) return "default: ${defaultAdapted()}"
    if (builtOnce() != "c;") return "once: ${builtOnce()}"
    return "OK"
}
