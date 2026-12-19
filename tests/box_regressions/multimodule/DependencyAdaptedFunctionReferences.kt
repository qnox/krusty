// A dependency body holds function references that kotlinc adapts to their expected function type:
// a result dropped for `Unit`, a default argument filled in, and a `vararg` filled from the
// function type's own parameters, each also over a bound receiver. On Native and Wasm the body is lowered from the library's KLIB,
// where each adapted reference is a block that declares its adapter function.
// MODULE: lib
var log = ""

fun record(value: Int): Int {
    log += "r$value;"
    return value
}

fun withDefault(first: Int, second: Int = 10): Int = first + second

fun joined(vararg values: Int): Int = values.sum()

fun applyUnit(action: (Int) -> Unit, argument: Int) = action(argument)

fun unitAdapted(): String {
    log = ""
    applyUnit(::record, 3)
    return log
}

fun defaultAdapted(): Int {
    val reference: (Int) -> Int = ::withDefault
    return reference(5)
}

fun varargAdapted(): Int {
    val reference: (Int, Int, Int) -> Int = ::joined
    return reference(1, 2, 3)
}

class Counter {
    var total = 0

    fun add(value: Int): Int {
        total += value
        return total
    }

    fun addWithDefault(first: Int, second: Int = 100): Int = first + second
}

// The bound receiver is evaluated once, when the reference is built.
fun boundUnitAdapted(): Int {
    var built = 0
    fun counter(): Counter {
        built++
        return Counter()
    }
    val target = counter()
    val reference: (Int) -> Unit = target::add
    reference(2)
    reference(3)
    return target.total * 10 + built
}

fun boundDefaultAdapted(): Int {
    val reference: (Int) -> Int = Counter()::addWithDefault
    return reference(1)
}

// MODULE: main(lib)
fun box(): String {
    if (unitAdapted() != "r3;") return "unit: ${unitAdapted()}"
    if (defaultAdapted() != 15) return "default: ${defaultAdapted()}"
    if (varargAdapted() != 6) return "vararg: ${varargAdapted()}"
    if (boundUnitAdapted() != 51) return "bound unit: ${boundUnitAdapted()}"
    if (boundDefaultAdapted() != 101) return "bound default: ${boundDefaultAdapted()}"
    return "OK"
}
