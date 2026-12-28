class Step(val value: Int) {
    operator fun inc(): Step = Step(value + 1)
    operator fun dec(): Step = Step(value - 1)
}

class Counter(var step: Step) {
    var count: Int = 0

    @JvmField
    var field: Step = Step(0)
}

class Holder(val counter: Counter)

object Registry {
    var step = Step(0)
}

fun incrementThroughVar(counter: Counter) {
    var local = counter
    local.step++
}

fun incrementThroughParameter(counter: Counter) {
    counter.step++
}

fun incrementThroughCall(counter: Counter) {
    same(counter).step--
}

fun same(counter: Counter): Counter = counter

fun incrementThroughChain(holder: Holder) {
    holder.counter.step++
}

fun incrementField(counter: Counter) {
    counter.field++
}

fun incrementPrimitive(counter: Counter) {
    counter.count++
}

fun incrementObject() {
    Registry.step++
}

fun box(): String {
    val counter = Counter(Step(0))
    incrementThroughVar(counter)
    incrementThroughParameter(counter)
    incrementThroughCall(counter)
    incrementThroughChain(Holder(counter))
    incrementField(counter)
    incrementPrimitive(counter)
    incrementObject()
    if (counter.step.value != 2) return "fail step: ${counter.step.value}"
    if (counter.field.value != 1) return "fail field: ${counter.field.value}"
    if (counter.count != 1) return "fail count: ${counter.count}"
    if (Registry.step.value != 1) return "fail object: ${Registry.step.value}"
    return "OK"
}
