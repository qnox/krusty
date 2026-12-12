class Conn(var state: String = "") {
    fun close() {
        state += "closed;"
    }
}

fun connect(setup: ((Conn) -> Unit)?, outer: Conn?): Conn =
    outer ?: Conn().apply {
        setup?.invoke(this) ?: run {
            state += "default;"
        }
    }

fun nonUnitDiscarded(s: String?, log: MutableList<String>): String {
    s?.length ?: run {
        log.add("fallback")
        0
    }
    return log.joinToString(",")
}

fun earlyReturn(setup: (() -> Unit)?): String {
    setup?.invoke() ?: return "early"
    return "ran"
}

fun box(): String {
    val existing = Conn("outer;")
    if (connect(null, existing) !== existing) return "outer identity"
    if (connect(null, null).state != "default;") return "null setup"
    val configured = connect({ it.state += "custom;" }, null)
    if (configured.state != "custom;") return "custom setup: ${configured.state}"

    val log = mutableListOf<String>()
    if (nonUnitDiscarded(null, log) != "fallback") return "nonUnit null: $log"
    if (nonUnitDiscarded("abc", log) != "fallback") return "nonUnit non-null: $log"

    if (earlyReturn(null) != "early") return "early null"
    if (earlyReturn {} != "ran") return "early non-null"
    return "OK"
}
