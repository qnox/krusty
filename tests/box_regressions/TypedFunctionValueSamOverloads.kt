fun interface Action {
    fun run()
}

fun interface Producer<T> {
    fun make(): T
}

fun pick(action: Action): String = "action"

fun <T> pick(producer: Producer<T>): String = "producer"

fun box(): String {
    val effect: () -> Unit = {}
    val value: () -> String = { "value" }
    val typedUnit = pick(effect)
    val typedResult = pick(value)
    if (typedUnit != "action") return "fail () -> Unit: $typedUnit"
    if (typedResult != "producer") return "fail () -> String: $typedResult"
    return "OK"
}
