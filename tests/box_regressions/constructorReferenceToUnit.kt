fun useUnit(fn: () -> Unit) {
    fn.invoke()
}

var plainInit = false

class Plain {
    init {
        plainInit = true
    }
}

var withDefaultInit = false

class WithDefault(x: Int = 1) {
    init {
        withDefaultInit = true
    }
}

fun box(): String {
    useUnit(::Plain)
    if (!plainInit) return "fail plain"
    useUnit(::WithDefault)
    if (!withDefaultInit) return "fail default"
    return "OK"
}
