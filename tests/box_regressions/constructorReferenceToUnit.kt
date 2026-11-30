fun useUnit(fn: () -> Unit) {
    fn.invoke()
}

fun useOuter(outer: Outer, fn: (Outer) -> Unit) {
    fn.invoke(outer)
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

var innerInit = false

class Outer {
    inner class Inner {
        init {
            innerInit = true
        }
    }
}

fun box(): String {
    useUnit(::Plain)
    if (!plainInit) return "fail plain"
    useUnit(::WithDefault)
    if (!withDefaultInit) return "fail default"
    useOuter(Outer(), Outer::Inner)
    if (!innerInit) return "fail inner"
    return "OK"
}
